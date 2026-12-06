//! End-to-end check of the FTP source through the public Android API against a real FTP
//! server (see `android/scripts/ftp-test-server.py`). Prints results only; exits non-zero
//! on the first failed expectation.
//!
//! Usage: ftp_probe <plain-port> <tls-port> <served-root> <work-dir>
use std::sync::Arc;
use std::time::{Duration, Instant};

use moviebox_android::{
    CoreConfig, CoreError, DownloadControl, FtpEncoding, FtpEntryKind, FtpServerConfig,
    MovieBoxCore, sha256_file,
};

fn server(
    port: u16,
    tls: bool,
    user: Option<(&str, &str)>,
    pin: Option<String>,
) -> FtpServerConfig {
    FtpServerConfig {
        host: "127.0.0.1".into(),
        port,
        username: user.map(|u| u.0.to_string()),
        password: user.map(|u| u.1.to_string()),
        use_tls: tls,
        pinned_cert_sha256: pin,
        root_dir: "/".into(),
        encoding: FtpEncoding::Utf8,
        timeout_secs: 10,
    }
}

fn check(ok: bool, what: &str) {
    if ok {
        println!("PASS  {what}");
    } else {
        println!("FAIL  {what}");
        std::process::exit(1);
    }
}

fn block<T>(f: impl std::future::Future<Output = T>) -> T {
    futures::executor::block_on(f)
}

struct StderrLog;
impl log::Log for StderrLog {
    fn enabled(&self, m: &log::Metadata) -> bool {
        m.level() <= log::Level::Debug && !m.target().starts_with("rustls")
    }
    fn log(&self, r: &log::Record) {
        if self.enabled(r.metadata()) {
            eprintln!("[{}] {} {}", r.level(), r.target(), r.args());
        }
    }
    fn flush(&self) {}
}

fn main() {
    if std::env::var_os("FTP_PROBE_TRACE").is_some() {
        let _ = log::set_logger(&StderrLog);
        log::set_max_level(log::LevelFilter::Debug);
    }
    let a: Vec<String> = std::env::args().collect();
    let (plain, tls_port): (u16, u16) = (a[1].parse().unwrap(), a[2].parse().unwrap());
    let served = std::path::PathBuf::from(&a[3]);
    let work = std::path::PathBuf::from(&a[4]);
    let core = MovieBoxCore::new(CoreConfig {
        config_dir: work.join("c").to_string_lossy().into(),
        data_dir: work.join("d").to_string_lossy().into(),
        cache_dir: work.join("k").to_string_lossy().into(),
        file_logging: false,
    })
    .unwrap();

    // 1. Anonymous plain FTP.
    let anon = server(plain, false, None, None);
    let info = block(core.ftp_test_connection(anon.clone())).expect("anonymous login");
    check(
        !info.encrypted && info.supports_resume,
        "anonymous FTP login; REST supported, not encrypted",
    );

    // 2. Authentication is enforced.
    let wrong =
        block(core.ftp_test_connection(server(plain, false, Some(("tester", "nope")), None)));
    check(
        matches!(wrong, Err(CoreError::AuthenticationFailed { .. })),
        "wrong password -> AuthenticationFailed",
    );
    let user = server(plain, false, Some(("tester", "s3cret")), None);
    let login = block(core.ftp_test_connection(user.clone()));
    check(
        login.is_ok(),
        &format!(
            "authenticated login{}",
            login
                .as_ref()
                .err()
                .map(|e| format!(" ({e:?})"))
                .unwrap_or_default()
        ),
    );

    // 3. FTPS with a self-signed certificate: rejected until pinned.
    let untrusted =
        block(core.ftp_test_connection(server(tls_port, true, Some(("tester", "s3cret")), None)));
    let pin = match untrusted {
        Err(CoreError::UntrustedCertificate {
            sha256: Some(sha), ..
        }) => sha,
        other => {
            println!("unexpected: {other:?}");
            std::process::exit(1);
        }
    };
    check(
        pin.len() == 64,
        "self-signed FTPS -> UntrustedCertificate with SHA-256 fingerprint",
    );
    let wrong_pin = block(core.ftp_test_connection(server(
        tls_port,
        true,
        Some(("tester", "s3cret")),
        Some("ab".repeat(32)),
    )));
    check(
        matches!(wrong_pin, Err(CoreError::UntrustedCertificate { .. })),
        "a different pinned fingerprint is refused",
    );
    let secure = server(tls_port, true, Some(("tester", "s3cret")), Some(pin));
    let info = block(core.ftp_test_connection(secure.clone())).expect("pinned FTPS");
    check(
        info.encrypted,
        "pinned FTPS login (control + data encrypted)",
    );

    // 4. Browsing.
    let root = block(core.ftp_list(secure.clone(), "/".into())).unwrap();
    check(
        root.iter()
            .any(|e| e.name == "Movies" && e.kind == FtpEntryKind::Folder),
        "list / over FTPS shows folders",
    );
    let season = block(core.ftp_list(user.clone(), "/TV/Sample Show/Season 1".into())).unwrap();
    let ep = season
        .iter()
        .find(|e| e.name.contains("S01E02"))
        .expect("episode");
    let media = ep.media.clone().unwrap();
    check(
        media.season == Some(1) && media.episode == Some(2) && media.title == "Sample Show",
        "episode classification S01E02",
    );

    // 5. Search (crawl + cached index).
    let t = Instant::now();
    let found = block(core.ftp_search(anon.clone(), "test pattern".into(), true)).unwrap();
    check(
        found.entries.len() == 1 && !found.partial,
        &format!(
            "search 'test pattern' ({} files indexed, {:?})",
            found.indexed_files,
            t.elapsed()
        ),
    );
    let cached = block(core.ftp_search(anon.clone(), "sample show".into(), false)).unwrap();
    check(cached.entries.len() == 2, "search reuses the cached index");

    // 6. Streaming through the bridge: a real MP4 probed and decoded after seeks.
    let clip_path = "/Movies/Test Pattern (2024)/Test.Pattern.2024.720p.x264.mp4";
    let session = block(core.ftp_open_playback(secure.clone(), clip_path.into())).unwrap();
    check(session.is_seekable(), "FTPS playback session is seekable");
    let url = session.url();
    let probe = std::process::Command::new("ffprobe")
        .args([
            "-v",
            "error",
            "-show_entries",
            "format=duration:stream=codec_name",
            "-of",
            "csv=p=0",
            &url,
        ])
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&probe.stdout);
    check(
        probe.status.success() && text.contains("h264") && text.contains("aac"),
        &format!(
            "ffprobe over the bridge: {}",
            text.trim().replace('\n', " ")
        ),
    );
    for seek in ["3", "17", "28"] {
        let decode = std::process::Command::new("ffmpeg")
            .args([
                "-v", "error", "-ss", seek, "-i", &url, "-t", "1", "-f", "null", "-",
            ])
            .output()
            .unwrap();
        check(
            decode.status.success() && decode.stderr.is_empty(),
            &format!("seek to {seek}s and decode cleanly"),
        );
    }
    session.stop();

    // 7. Large file: random-offset range reads compare byte-for-byte with the source.
    let big = served.join("Movies/Large.Clip.2023.1080p.HEVC.mkv");
    let original = std::fs::read(&big).unwrap();
    let session = block(core.ftp_open_playback(
        user.clone(),
        "/Movies/Large.Clip.2023.1080p.HEVC.mkv".into(),
    ))
    .unwrap();
    let rt = tokio::runtime::Runtime::new().unwrap();
    let http = reqwest::Client::builder().no_proxy().build().unwrap();
    for (start, len) in [
        (0u64, 4096u64),
        (200_000_000, 65_536),
        (268_000_000, 435_456),
        (123_456_789, 1),
    ] {
        let end = start + len - 1;
        let body = rt
            .block_on(async {
                http.get(session.url())
                    .header("Range", format!("bytes={start}-{end}"))
                    .send()
                    .await
                    .unwrap()
                    .bytes()
                    .await
                    .unwrap()
            })
            .to_vec();
        check(
            body == original[start as usize..=end as usize],
            &format!("range {start}-{end} matches the source file"),
        );
    }
    session.stop();

    // 8. Download with pause and resume, verified by SHA-256.
    let dest = work.join("dl/Large.Clip.2023.1080p.HEVC.mkv");
    let _ = std::fs::remove_file(&dest);
    let control = DownloadControl::new();
    let pauser = {
        let c = Arc::clone(&control);
        std::thread::spawn(move || {
            while c.snapshot().downloaded_bytes < 64 * 1024 * 1024 {
                std::thread::sleep(Duration::from_millis(20));
            }
            c.request_pause();
        })
    };
    let first = block(core.ftp_download(
        user.clone(),
        "/Movies/Large.Clip.2023.1080p.HEVC.mkv".into(),
        dest.to_string_lossy().into(),
        Arc::clone(&control),
    ))
    .unwrap();
    let _ = pauser.join();
    check(
        !first.completed && first.bytes >= 64 * 1024 * 1024,
        &format!("download paused at {} MiB", first.bytes / 1_048_576),
    );
    let second = block(core.ftp_download(
        user,
        "/Movies/Large.Clip.2023.1080p.HEVC.mkv".into(),
        dest.to_string_lossy().into(),
        DownloadControl::new(),
    ))
    .unwrap();
    check(
        second.completed && second.bytes == original.len() as u64,
        "download resumed and completed",
    );
    let want = sha256_file(big.to_string_lossy().into()).unwrap();
    let got = sha256_file(dest.to_string_lossy().into()).unwrap();
    check(want == got, "downloaded file SHA-256 matches the source");
    println!("ALL FTP CHECKS PASSED");
}
