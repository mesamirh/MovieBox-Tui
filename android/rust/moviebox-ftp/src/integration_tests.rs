//! End-to-end tests against the in-process mock FTP server (see `testing.rs`).
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use crate::testing::{MockFtpServer, MockOptions};
use crate::{
    CrawlLimits, FtpBridge, FtpConfig, FtpSession, FtpSourceError, TransferOutcome, download_file,
};

fn movie_bytes(len: usize) -> Vec<u8> {
    (0..len).map(|i| (i % 251) as u8).collect()
}

fn tree() -> Vec<(&'static str, Vec<u8>)> {
    vec![
        (
            "/Movies/Inception (2010)/Inception.2010.1080p.x265.mkv",
            movie_bytes(300_000),
        ),
        ("/Movies/Interstellar.2014.720p.mp4", movie_bytes(1_000)),
        (
            "/TV/Breaking Bad/Season 1/Breaking.Bad.S01E01.mkv",
            movie_bytes(2_000),
        ),
        (
            "/TV/Breaking Bad/Season 1/Breaking.Bad.S01E02.mkv",
            movie_bytes(2_000),
        ),
        ("/TV/Breaking Bad/Season 1/notes.txt", b"not media".to_vec()),
    ]
}

fn config(server: &MockFtpServer) -> FtpConfig {
    let mut config = FtpConfig::anonymous("127.0.0.1", server.port);
    config.connect_timeout = Duration::from_secs(5);
    config
}

fn http() -> reqwest::Client {
    reqwest::Client::builder().no_proxy().build().unwrap()
}

#[tokio::test]
async fn anonymous_listing_uses_mlsd_and_sorts_folders_first() {
    let server = MockFtpServer::start(tree(), MockOptions::default()).await;
    let mut session = FtpSession::connect(&config(&server)).await.unwrap();
    assert!(session.capabilities.rest && session.capabilities.mlsd);
    let root = session.list("/").await.unwrap();
    assert_eq!(
        root.iter().map(|e| e.name.as_str()).collect::<Vec<_>>(),
        vec!["Movies", "TV"]
    );
    assert!(root.iter().all(|e| e.is_dir));
    let movies = session.list("/Movies").await.unwrap();
    assert_eq!(movies[0].name, "Inception (2010)");
    assert!(movies[0].is_dir);
    assert_eq!(movies[1].path, "/Movies/Interstellar.2014.720p.mp4");
    assert_eq!(movies[1].size, Some(1_000));
    assert!(server.commands().iter().any(|c| c.starts_with("MLSD")));
}

#[tokio::test]
async fn list_falls_back_to_unix_listing_and_pasv_ignoring_the_advertised_ip() {
    let options = MockOptions {
        mlsd: false,
        epsv: false,
        ..MockOptions::default()
    };
    let server = MockFtpServer::start(tree(), options).await;
    let mut session = FtpSession::connect(&config(&server)).await.unwrap();
    let season = session.list("/TV/Breaking Bad/Season 1").await.unwrap();
    assert_eq!(season.len(), 3);
    assert_eq!(season[0].name, "Breaking.Bad.S01E01.mkv");
    let commands = server.commands();
    assert!(
        commands.iter().any(|c| c == "PASV"),
        "fell back to PASV: {commands:?}"
    );
    assert!(commands.iter().any(|c| c.starts_with("LIST")));
}

#[tokio::test]
async fn authentication_is_enforced_and_passwords_are_never_logged() {
    let options = MockOptions {
        credentials: Some(("alice".into(), "s3cret".into())),
        ..MockOptions::default()
    };
    let server = MockFtpServer::start(tree(), options).await;
    let mut wrong = config(&server);
    wrong.username = Some("alice".into());
    wrong.password = Some("nope".into());
    assert!(matches!(
        FtpSession::connect(&wrong).await,
        Err(FtpSourceError::Authentication)
    ));
    let anonymous = config(&server);
    assert!(matches!(
        FtpSession::connect(&anonymous).await,
        Err(FtpSourceError::Authentication)
    ));

    let mut right = config(&server);
    right.username = Some("alice".into());
    right.password = Some("s3cret".into());
    let mut session = FtpSession::connect(&right).await.unwrap();
    assert!(!session.list("/Movies").await.unwrap().is_empty());
    assert!(
        server
            .commands()
            .iter()
            .all(|c| !c.contains("s3cret") && !c.contains("nope"))
    );
}

#[tokio::test]
async fn index_and_search_find_media_only() {
    let server = MockFtpServer::start(tree(), MockOptions::default()).await;
    let cfg = config(&server);
    let mut session = FtpSession::connect(&cfg).await.unwrap();
    let index =
        crate::index::build_index(&mut session, &cfg.cache_key(), "/", CrawlLimits::default())
            .await;
    assert!(!index.partial);
    assert_eq!(index.files.len(), 4, "the .txt file is not indexed");
    let hits: Vec<&str> = crate::index::search(&index, "breaking bad", 10)
        .iter()
        .map(|f| f.path.as_str())
        .collect();
    assert_eq!(hits.len(), 2);
    assert!(hits[0].ends_with("S01E01.mkv"));

    let limited = CrawlLimits {
        max_dirs: 1,
        ..CrawlLimits::default()
    };
    let mut session = FtpSession::connect(&cfg).await.unwrap();
    let partial = crate::index::build_index(&mut session, &cfg.cache_key(), "/", limited).await;
    assert!(partial.partial);
}

#[tokio::test]
async fn bridge_streams_whole_files_ranges_and_rejects_bad_tokens() {
    let server = MockFtpServer::start(tree(), MockOptions::default()).await;
    let path = "/Movies/Inception (2010)/Inception.2010.1080p.x265.mkv".to_string();
    let bridge = FtpBridge::start(config(&server), path).await.unwrap();
    assert!(bridge.seekable());
    assert_eq!(bridge.size(), Some(300_000));
    assert!(bridge.url().ends_with("/Inception.2010.1080p.x265.mkv"));
    let expected = movie_bytes(300_000);
    let client = http();

    let full = client.get(bridge.url()).send().await.unwrap();
    assert_eq!(full.status(), 200);
    assert_eq!(full.headers()["accept-ranges"], "bytes");
    assert_eq!(full.headers()["content-type"], "video/x-matroska");
    assert_eq!(full.bytes().await.unwrap().as_ref(), expected.as_slice());

    // Seeks: several ranged reads in a row, like a player scrubbing.
    for (start, end) in [(250_000u64, 250_999u64), (10, 19), (299_990, 299_999)] {
        let response = client
            .get(bridge.url())
            .header("Range", format!("bytes={start}-{end}"))
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), 206);
        assert_eq!(
            response.headers()["content-range"],
            format!("bytes {start}-{end}/300000")
        );
        let body = response.bytes().await.unwrap();
        assert_eq!(body.as_ref(), &expected[start as usize..=end as usize]);
    }
    let open_ended = client
        .get(bridge.url())
        .header("Range", "bytes=299000-")
        .send()
        .await
        .unwrap();
    assert_eq!(open_ended.bytes().await.unwrap().len(), 1_000);
    assert!(server.commands().iter().any(|c| c == "REST 250000"));

    let head = client.head(bridge.url()).send().await.unwrap();
    assert_eq!(head.headers()["content-length"], "300000");
    let past_end = client
        .get(bridge.url())
        .header("Range", "bytes=400000-")
        .send()
        .await
        .unwrap();
    assert_eq!(past_end.status(), 416);

    let forged = bridge
        .url()
        .replace(&bridge.url().split('/').nth(3).unwrap().to_string(), "0000");
    assert_eq!(client.get(forged).send().await.unwrap().status(), 404);
}

#[tokio::test]
async fn bridge_without_rest_is_sequential_only() {
    let options = MockOptions {
        rest: false,
        ..MockOptions::default()
    };
    let server = MockFtpServer::start(tree(), options).await;
    let bridge = FtpBridge::start(config(&server), "/Movies/Interstellar.2014.720p.mp4".into())
        .await
        .unwrap();
    assert!(!bridge.seekable());
    let client = http();
    let full = client.get(bridge.url()).send().await.unwrap();
    assert_eq!(full.headers()["accept-ranges"], "none");
    assert_eq!(full.bytes().await.unwrap().len(), 1_000);
    let seek = client
        .get(bridge.url())
        .header("Range", "bytes=500-")
        .send()
        .await
        .unwrap();
    assert_eq!(seek.status(), 416);
}

#[tokio::test]
async fn bridge_stops_serving_after_shutdown() {
    let server = MockFtpServer::start(tree(), MockOptions::default()).await;
    let bridge = FtpBridge::start(config(&server), "/Movies/Interstellar.2014.720p.mp4".into())
        .await
        .unwrap();
    let url = bridge.url();
    drop(bridge);
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(http().get(url).send().await.is_err());
}

#[tokio::test]
async fn downloads_complete_and_resume_after_pause() {
    let server = MockFtpServer::start(tree(), MockOptions::default()).await;
    let dir = tempfile::tempdir().unwrap();
    let dest = dir.path().join("out/Inception.mkv");
    let remote = "/Movies/Inception (2010)/Inception.2010.1080p.x265.mkv";

    // Pause as soon as the first progress report arrives.
    let pause = Arc::new(AtomicBool::new(false));
    let flag = Arc::clone(&pause);
    let first = download_file(
        &config(&server),
        remote,
        &dest,
        Arc::clone(&pause),
        move |_| flag.store(true, Ordering::Relaxed),
    )
    .await;
    // Small files may finish before the first report; both outcomes are valid.
    if let Ok(TransferOutcome::Paused { bytes }) = first {
        assert!(bytes < 300_000);
        assert!(crate::partial_path(&dest).exists());
        let resumed = download_file(
            &config(&server),
            remote,
            &dest,
            Arc::new(AtomicBool::new(false)),
            |_| {},
        )
        .await
        .unwrap();
        assert_eq!(resumed, TransferOutcome::Completed { bytes: 300_000 });
        assert!(server.commands().iter().any(|c| c.starts_with("REST ")));
    }
    assert_eq!(std::fs::read(&dest).unwrap(), movie_bytes(300_000));
    assert!(!crate::partial_path(&dest).exists());
}

#[tokio::test]
async fn interrupted_transfers_are_retried_from_where_they_stopped() {
    let options = MockOptions {
        drop_first_transfer_after: Some(100_000),
        ..MockOptions::default()
    };
    let server = MockFtpServer::start(tree(), options).await;
    let dir = tempfile::tempdir().unwrap();
    let dest = dir.path().join("Inception.mkv");
    let outcome = download_file(
        &config(&server),
        "/Movies/Inception (2010)/Inception.2010.1080p.x265.mkv",
        &dest,
        Arc::new(AtomicBool::new(false)),
        |_| {},
    )
    .await
    .unwrap();
    assert_eq!(outcome, TransferOutcome::Completed { bytes: 300_000 });
    assert_eq!(std::fs::read(&dest).unwrap(), movie_bytes(300_000));
    assert!(
        server.commands().iter().any(|c| c == "REST 100000"),
        "{:?}",
        server.commands()
    );
}

#[tokio::test]
async fn partial_files_restart_when_the_server_cannot_resume() {
    let options = MockOptions {
        rest: false,
        ..MockOptions::default()
    };
    let server = MockFtpServer::start(tree(), options).await;
    let dir = tempfile::tempdir().unwrap();
    let dest = dir.path().join("Interstellar.mp4");
    std::fs::write(crate::partial_path(&dest), vec![0xEE; 400]).unwrap();
    let outcome = download_file(
        &config(&server),
        "/Movies/Interstellar.2014.720p.mp4",
        &dest,
        Arc::new(AtomicBool::new(false)),
        |_| {},
    )
    .await
    .unwrap();
    assert_eq!(outcome, TransferOutcome::Completed { bytes: 1_000 });
    assert_eq!(std::fs::read(&dest).unwrap(), movie_bytes(1_000));
    assert!(server.commands().iter().all(|c| !c.starts_with("REST")));
}

#[tokio::test]
async fn busy_servers_and_missing_files_have_clear_errors() {
    let options = MockOptions {
        max_sessions: Some(0),
        ..MockOptions::default()
    };
    let busy = MockFtpServer::start(tree(), options).await;
    assert!(matches!(
        FtpSession::connect(&config(&busy)).await,
        Err(FtpSourceError::Busy) | Err(FtpSourceError::Connect(_))
    ));

    let server = MockFtpServer::start(tree(), MockOptions::default()).await;
    let dir = tempfile::tempdir().unwrap();
    let missing = download_file(
        &config(&server),
        "/nope.mkv",
        &dir.path().join("x.mkv"),
        Arc::new(AtomicBool::new(false)),
        |_| {},
    )
    .await;
    assert!(
        matches!(missing, Err(FtpSourceError::NotFound(_))),
        "{missing:?}"
    );
    let unreachable = FtpConfig {
        connect_timeout: Duration::from_millis(300),
        ..FtpConfig::anonymous("127.0.0.1", 9)
    };
    assert!(FtpSession::connect(&unreachable).await.is_err());
}
