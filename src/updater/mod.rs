pub mod apply;
pub mod artifact;
pub mod check;
pub mod download;
pub mod extract;
pub mod verify;

pub use apply::{
    InstallationEnvironment, SelfUpdateOutcome, apply_staged_binary,
    apply_staged_binary_with_relaunch, detect_environment, is_homebrew_managed, is_scoop_managed,
    is_writable, resolve_executable_path, restart_process,
};
pub use artifact::{Release, ReleaseAsset, TargetPlatform, is_termux_environment};
pub use check::{check, check_release, is_newer};

static UPDATE_CANCELLED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static UPDATE_CANCEL_NOTIFY: tokio::sync::Notify = tokio::sync::Notify::const_new();

pub fn request_update_cancel() {
    UPDATE_CANCELLED.store(true, std::sync::atomic::Ordering::SeqCst);
    UPDATE_CANCEL_NOTIFY.notify_waiters();
}

pub fn reset_update_cancel() {
    UPDATE_CANCELLED.store(false, std::sync::atomic::Ordering::SeqCst);
}

pub fn update_cancel_requested() -> bool {
    UPDATE_CANCELLED.load(std::sync::atomic::Ordering::SeqCst)
}

pub async fn update_cancel_notified() {
    if update_cancel_requested() {
        return;
    }
    UPDATE_CANCEL_NOTIFY.notified().await;
}

struct UniqueTempDir(std::path::PathBuf);

impl UniqueTempDir {
    fn new(prefix: &str) -> Result<Self, String> {
        static COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        for _ in 0..100 {
            let n = COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let nanos = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or_default();
            let dir =
                std::env::temp_dir().join(format!("{prefix}{}_{nanos}_{n}", std::process::id()));
            match std::fs::create_dir(&dir) {
                Ok(()) => return Ok(Self(dir)),
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(format!("failed to create temporary update directory: {e}")),
            }
        }
        Err("failed to create temporary update directory: too many collisions".to_string())
    }

    fn path(&self) -> &std::path::Path {
        &self.0
    }
}

impl Drop for UniqueTempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SignatureAction {
    Listed,
    FallbackTry,
    Refuse,
}

fn is_legacy_unsigned_tag(tag_name: &str) -> bool {
    let Some((nums, _)) = check::parse_version(tag_name) else {
        return false;
    };
    let major = nums.first().copied().unwrap_or(0);
    let minor = nums.get(1).copied().unwrap_or(0);
    let patch = nums.get(2).copied().unwrap_or(0);
    (major, minor, patch) <= (0, 1, 30)
}

fn signature_action(release: &Release) -> SignatureAction {
    if release.assets.iter().any(|a| a.name == "SHA256SUMS.sig") {
        SignatureAction::Listed
    } else if release.assets.is_empty() && is_legacy_unsigned_tag(&release.tag_name) {
        SignatureAction::FallbackTry
    } else if release.assets.is_empty() {
        SignatureAction::Listed
    } else {
        SignatureAction::Refuse
    }
}

fn verify_signed_checksums(
    content: &str,
    signature_b64: &str,
    tag_name: &str,
) -> Result<(), String> {
    verify::verify_signature(content, signature_b64)?;
    let expected = format!("# release {tag_name}");
    if !content.lines().any(|line| line.trim() == expected) {
        return Err("signed checksums do not match this release tag".to_string());
    }
    Ok(())
}

pub async fn perform_self_update(
    release: &Release,
    progress_sender: Option<&tokio::sync::mpsc::UnboundedSender<String>>,
) -> Result<SelfUpdateOutcome, String> {
    perform_self_update_with_relaunch(release, progress_sender, true).await
}

pub async fn perform_self_update_with_relaunch(
    release: &Release,
    progress_sender: Option<&tokio::sync::mpsc::UnboundedSender<String>>,
    relaunch: bool,
) -> Result<SelfUpdateOutcome, String> {
    let current_exe = std::env::current_exe()
        .map_err(|e| format!("failed to get current executable path: {e}"))?;

    let env = detect_environment(&current_exe);
    if let Some(instruction) = env.upgrade_instruction() {
        return Ok(SelfUpdateOutcome::RequiresManualUpgrade(
            instruction.to_string(),
        ));
    }

    let sig_action = signature_action(release);
    if sig_action == SignatureAction::Refuse {
        return Err("release is not signed (no SHA256SUMS.sig); refusing self-update".to_string());
    }

    let platform = TargetPlatform::current().ok_or_else(|| {
        "current operating system or architecture is not supported for in-app self-update"
            .to_string()
    })?;

    let asset = release.find_compatible_asset(platform).ok_or_else(|| {
        format!(
            "no compatible release asset found for platform {:?}",
            platform
        )
    })?;

    let checksum_asset = release
        .find_checksum_asset()
        .ok_or_else(|| "no SHA256SUMS checksum file found in GitHub release".to_string())?;
    let temp_dir = UniqueTempDir::new("moviebox_update_")?;

    let archive_path = temp_dir.path().join(&asset.name);
    let staged_binary_path = apply::persistent_staging_path(&current_exe);

    if let Some(tx) = progress_sender {
        let _ = tx.send(format!("Downloading {}...", asset.name));
    }
    let sig_url = release
        .find_signature_asset()
        .map(|a| a.download_url.clone());
    let checksum_url = checksum_asset.download_url.clone();
    let download_all = async {
        tokio::try_join!(
            download::download_file(
                &asset.download_url,
                &archive_path,
                asset.size,
                progress_sender,
            ),
            async {
                let (sums_res, sig_res) =
                    tokio::join!(download::download_text(&checksum_url), async {
                        match &sig_url {
                            Some(url) => Some(download::download_text(url).await),
                            None => None,
                        }
                    });
                let sums = sums_res?;
                if sig_action == SignatureAction::Listed {
                    match &sig_res {
                        Some(Ok(_)) => {}
                        Some(Err(e)) => {
                            return Err(format!("failed to download release signature: {e}"));
                        }
                        None => {
                            return Err(
                                "release signature asset missing; refusing self-update".to_string()
                            );
                        }
                    }
                }
                Ok::<_, String>((sums, sig_res))
            }
        )
    };
    let (archive_hash, (sha256sums_content, sig_result)) = tokio::select! {
        res = download_all => res?,
        _ = update_cancel_notified() => {
            return Err("update cancelled by user".to_string());
        }
    };

    if let Some(tx) = progress_sender {
        let _ = tx.send("Verifying release signature...".to_string());
    }
    match sig_action {
        SignatureAction::Refuse => unreachable!(),
        SignatureAction::Listed => match sig_result {
            Some(Ok(sig)) => verify_signed_checksums(&sha256sums_content, &sig, &release.tag_name)?,
            Some(Err(e)) => {
                return Err(format!("failed to download release signature: {e}"));
            }
            None => {
                return Err("release signature asset missing; refusing self-update".to_string());
            }
        },
        SignatureAction::FallbackTry => match sig_result {
            Some(Ok(sig)) => verify_signed_checksums(&sha256sums_content, &sig, &release.tag_name)?,
            Some(Err(e)) => log::warn!(
                "no release signature available ({e}); proceeding with checksum-only verification"
            ),
            None => log::warn!(
                "no release signature available; proceeding with checksum-only verification"
            ),
        },
    }

    if let Some(tx) = progress_sender {
        let _ = tx.send("Verifying SHA-256 integrity...".to_string());
    }
    let expected_hash = verify::parse_sha256sums(&sha256sums_content, &asset.name)?;
    if archive_hash != expected_hash {
        return Err(format!(
            "checksum mismatch for {}: expected {expected_hash}, got {archive_hash}",
            asset.name
        ));
    }

    if let Some(tx) = progress_sender {
        let _ = tx.send("Extracting binary from release archive...".to_string());
    }
    extract::extract_binary(
        &archive_path,
        &asset.name,
        platform.expected_binary_name(),
        &staged_binary_path,
    )?;

    if let Some(tx) = progress_sender {
        let _ = tx.send("Verifying staged binary starts...".to_string());
    }
    let smoke_res = tokio::select! {
        res = smoke_test_binary(&staged_binary_path) => res,
        _ = update_cancel_notified() => {
            let _ = std::fs::remove_file(&staged_binary_path);
            return Err("update cancelled by user".to_string());
        }
    };
    if let Err(e) = smoke_res {
        let _ = std::fs::remove_file(&staged_binary_path);
        return Err(e);
    }

    if let Some(tx) = progress_sender {
        let _ = tx.send("Applying update to executable...".to_string());
    }
    if update_cancel_requested() {
        let _ = std::fs::remove_file(&staged_binary_path);
        return Err("update cancelled by user".to_string());
    }
    let outcome = apply_staged_binary_with_relaunch(&staged_binary_path, &current_exe, relaunch)?;

    Ok(outcome)
}

async fn smoke_test_binary(path: &std::path::Path) -> Result<(), String> {
    let mut cmd = tokio::process::Command::new(path);
    cmd.arg("--version").kill_on_drop(true);
    let output = tokio::time::timeout(std::time::Duration::from_secs(10), cmd.output())
        .await
        .map_err(|_| format!("staged binary smoke test timed out: {}", path.display()))?
        .map_err(|e| format!("staged binary smoke test failed to run: {e}"))?;
    if output.status.success() {
        Ok(())
    } else {
        Err(format!(
            "staged binary `--version` exited with {}",
            output.status
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_signature_action_table() {
        let with_sig = Release {
            assets: vec![ReleaseAsset {
                name: "SHA256SUMS.sig".to_string(),
                download_url: "https://example.com/sig".to_string(),
                size: None,
            }],
            ..sample_release_with_all_assets()
        };
        assert_eq!(signature_action(&with_sig), SignatureAction::Listed);

        let unsigned = sample_release_with_all_assets();
        assert_eq!(signature_action(&unsigned), SignatureAction::Refuse);

        let fallback = Release {
            assets: Vec::new(),
            ..unsigned.clone()
        };
        assert_eq!(signature_action(&fallback), SignatureAction::FallbackTry);
    }

    #[test]
    fn test_is_newer_versions() {
        assert!(is_newer("0.1.9", "0.1.10"));
        assert!(is_newer("0.1.10", "0.1.11"));
        assert!(is_newer("0.1.12", "0.1.13"));
        assert!(is_newer("1.9.0", "1.10.0"));
        assert!(is_newer("0.9.9", "1.0.0"));

        assert!(!is_newer("0.1.12", "0.1.12"));
        assert!(!is_newer("1.0.0", "1.0.0"));

        assert!(!is_newer("0.1.13", "0.1.12"));
        assert!(!is_newer("1.10.0", "1.9.0"));
        assert!(!is_newer("2.0.0", "1.9.9"));

        assert!(is_newer("v0.1.9", "v0.1.10"));
        assert!(is_newer("0.1.9", "v0.1.10"));
        assert!(is_newer("v0.1.9", "0.1.10"));
        assert!(!is_newer("v0.1.12", "v0.1.12"));
        assert!(!is_newer("v0.1.13", "v0.1.12"));

        assert!(is_newer("1.0.0-beta", "1.0.0"));
        assert!(is_newer("1.0.0-rc.1", "1.0.0"));
        assert!(is_newer("1.0.0-beta.1", "1.0.0-beta.2"));
        assert!(!is_newer("1.0.0", "1.0.0-beta"));
    }

    #[test]
    fn test_is_newer_ignores_build_metadata() {
        assert!(!is_newer("1.0.0", "1.0.0+build"));
        assert!(!is_newer("1.0.0+build", "1.0.0"));
        assert!(!is_newer("1.0.0+build", "0.9.9"));
        assert!(!is_newer("1.0.0-alpha+001", "1.0.0-alpha+002"));
        assert!(!is_newer("1.0.0-alpha+002", "1.0.0-alpha+001"));
        assert!(is_newer("1.0.0+build", "1.0.1"));
    }

    #[test]
    fn test_is_newer_non_semver_fallback() {
        assert!(is_newer("0.1.12", "custom-build-1"));
        assert!(!is_newer("custom-build-1", "custom-build-1"));
    }

    #[test]
    fn test_release_json_deserialization() {
        let raw_json = "{\"tag_name\": \"v0.1.13\", \"body\": \"### New Features\\n- Added cool feature\\n- Fixed bugs\"}";
        let item: serde_json::Value = serde_json::from_str(raw_json).unwrap();
        let tag = item["tag_name"].as_str().unwrap();
        let notes = item["body"].as_str().unwrap_or("").to_string();
        let release = Release {
            version: tag.trim_start_matches('v').to_string(),
            tag_name: tag.to_string(),
            notes,
            assets: Vec::new(),
        };
        assert_eq!(release.version, "0.1.13");
        assert!(release.notes.contains("### New Features"));
    }

    #[test]
    fn test_release_json_missing_body_graceful() {
        let raw_json = "{\"tag_name\": \"v0.1.13\"}";
        let item: serde_json::Value = serde_json::from_str(raw_json).unwrap();
        let tag = item["tag_name"].as_str().unwrap();
        let notes = item["body"].as_str().unwrap_or("").to_string();
        assert_eq!(notes, "");
        assert_eq!(tag.trim_start_matches('v'), "0.1.13");
    }

    fn sample_release_with_all_assets() -> Release {
        Release {
            version: "0.1.13".to_string(),
            tag_name: "v0.1.13".to_string(),
            notes: "Bug fixes and improvements".to_string(),
            assets: vec![
                ReleaseAsset {
                    name: "MovieBox_macOS_Universal.tar.gz".to_string(),
                    download_url: "https://github.com/mesamirh/MovieBox-Tui/releases/download/v0.1.13/MovieBox_macOS_Universal.tar.gz".to_string(),
                    size: Some(15_000_000),
                },
                ReleaseAsset {
                    name: "MovieBox_Linux_x64.tar.gz".to_string(),
                    download_url: "https://github.com/mesamirh/MovieBox-Tui/releases/download/v0.1.13/MovieBox_Linux_x64.tar.gz".to_string(),
                    size: Some(12_000_000),
                },
                ReleaseAsset {
                    name: "MovieBox_Linux_arm64.tar.gz".to_string(),
                    download_url: "https://github.com/mesamirh/MovieBox-Tui/releases/download/v0.1.13/MovieBox_Linux_arm64.tar.gz".to_string(),
                    size: Some(11_500_000),
                },
                ReleaseAsset {
                    name: "MovieBox_macOS_arm64.tar.gz".to_string(),
                    download_url: "https://github.com/mesamirh/MovieBox-Tui/releases/download/v0.1.13/MovieBox_macOS_arm64.tar.gz".to_string(),
                    size: Some(8_000_000),
                },
                ReleaseAsset {
                    name: "MovieBox_macOS_x64.tar.gz".to_string(),
                    download_url: "https://github.com/mesamirh/MovieBox-Tui/releases/download/v0.1.13/MovieBox_macOS_x64.tar.gz".to_string(),
                    size: Some(8_500_000),
                },
                ReleaseAsset {
                    name: "MovieBox_Linux_armv7.tar.gz".to_string(),
                    download_url: "https://github.com/mesamirh/MovieBox-Tui/releases/download/v0.1.13/MovieBox_Linux_armv7.tar.gz".to_string(),
                    size: Some(10_000_000),
                },
                ReleaseAsset {
                    name: "MovieBox_Windows_x64.zip".to_string(),
                    download_url: "https://github.com/mesamirh/MovieBox-Tui/releases/download/v0.1.13/MovieBox_Windows_x64.zip".to_string(),
                    size: Some(13_000_000),
                },
                ReleaseAsset {
                    name: "MovieBox_Windows_arm64.zip".to_string(),
                    download_url: "https://github.com/mesamirh/MovieBox-Tui/releases/download/v0.1.13/MovieBox_Windows_arm64.zip".to_string(),
                    size: Some(12_500_000),
                },
                ReleaseAsset {
                    name: "SHA256SUMS".to_string(),
                    download_url: "https://github.com/mesamirh/MovieBox-Tui/releases/download/v0.1.13/SHA256SUMS".to_string(),
                    size: Some(512),
                },
            ],
        }
    }

    #[test]
    fn test_update_asset_selection_for_current_platform() {
        let release = sample_release_with_all_assets();

        let mac_platform = TargetPlatform::detect("macos", "aarch64", false).unwrap();
        let mac_asset = release.find_compatible_asset(mac_platform).unwrap();
        assert_eq!(mac_asset.name, "MovieBox_macOS_arm64.tar.gz");

        let mac_x64 = TargetPlatform::detect("macos", "x86_64", false).unwrap();
        assert_eq!(
            release.find_compatible_asset(mac_x64).unwrap().name,
            "MovieBox_macOS_x64.tar.gz"
        );

        let linux_armv7 = TargetPlatform::detect("linux", "arm", false).unwrap();
        assert_eq!(
            release.find_compatible_asset(linux_armv7).unwrap().name,
            "MovieBox_Linux_armv7.tar.gz"
        );

        let linux_x64 = TargetPlatform::detect("linux", "x86_64", false).unwrap();
        let linux_x64_asset = release.find_compatible_asset(linux_x64).unwrap();
        assert_eq!(linux_x64_asset.name, "MovieBox_Linux_x64.tar.gz");

        let linux_arm64 = TargetPlatform::detect("linux", "aarch64", false).unwrap();
        let linux_arm64_asset = release.find_compatible_asset(linux_arm64).unwrap();
        assert_eq!(linux_arm64_asset.name, "MovieBox_Linux_arm64.tar.gz");

        let win_x64 = TargetPlatform::detect("windows", "x86_64", false).unwrap();
        let win_x64_asset = release.find_compatible_asset(win_x64).unwrap();
        assert_eq!(win_x64_asset.name, "MovieBox_Windows_x64.zip");

        let win_arm64 = TargetPlatform::detect("windows", "arm64", false).unwrap();
        let win_arm64_asset = release.find_compatible_asset(win_arm64).unwrap();
        assert_eq!(win_arm64_asset.name, "MovieBox_Windows_arm64.zip");

        let checksum = release.find_checksum_asset().unwrap();
        assert_eq!(checksum.name, "SHA256SUMS");
    }

    #[test]
    fn test_mac_per_arch_falls_back_to_universal_asset() {
        let release = Release {
            assets: vec![ReleaseAsset {
                name: "MovieBox_macOS_Universal.tar.gz".to_string(),
                download_url: "https://example.com/universal.tar.gz".to_string(),
                size: Some(15_000_000),
            }],
            ..sample_release_with_all_assets()
        };
        let mac = TargetPlatform::detect("macos", "arm64", false).unwrap();
        assert_eq!(
            release.find_compatible_asset(mac).unwrap().name,
            "MovieBox_macOS_Universal.tar.gz"
        );
    }

    #[test]
    fn test_update_asset_missing_for_current_platform() {
        let partial_release = Release {
            version: "0.1.13".to_string(),
            tag_name: "v0.1.13".to_string(),
            notes: "Partial release".to_string(),
            assets: vec![ReleaseAsset {
                name: "MovieBox_Linux_x64.tar.gz".to_string(),
                download_url: "https://...".to_string(),
                size: Some(1000),
            }],
        };

        let mac = TargetPlatform::detect("macos", "arm64", false).unwrap();
        assert!(partial_release.find_compatible_asset(mac).is_none());

        let win = TargetPlatform::detect("windows", "x86_64", false).unwrap();
        assert!(partial_release.find_compatible_asset(win).is_none());
    }

    #[test]
    fn test_update_asset_rejects_wrong_architecture() {
        assert!(TargetPlatform::detect("linux", "mips", false).is_none());
        assert!(TargetPlatform::detect("linux", "riscv64", false).is_none());
        assert!(TargetPlatform::detect("windows", "ia64", false).is_none());
    }

    #[test]
    fn test_update_asset_rejects_wrong_platform() {
        assert!(TargetPlatform::detect("freebsd", "x86_64", false).is_none());
        assert!(TargetPlatform::detect("openbsd", "x86_64", false).is_none());
        assert!(TargetPlatform::detect("solaris", "x86_64", false).is_none());
    }

    #[test]
    fn test_update_asset_termux_is_protected_from_glibc_binary() {
        assert!(TargetPlatform::detect("linux", "aarch64", true).is_none());
        assert!(TargetPlatform::detect("linux", "x86_64", true).is_none());
        assert!(TargetPlatform::detect("android", "aarch64", false).is_none());
    }

    #[test]
    fn test_update_asset_multiple_candidates_deterministic() {
        let release = sample_release_with_all_assets();
        let platform = TargetPlatform::LinuxX64;
        let a1 = release.find_compatible_asset(platform);
        let a2 = release.find_compatible_asset(platform);
        assert_eq!(a1, a2);
        assert_eq!(a1.unwrap().name, "MovieBox_Linux_x64.tar.gz");
    }
}
