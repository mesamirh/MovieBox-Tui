//! Live end-to-end check of the download pipeline through the public Android API:
//! list streams → start download → pause part-way → resume → verify the output file.
//!
//! Usage: download_probe <provider-key> <id> <season> <episode> <out-dir> [pause-after-mb] [prefer=dash|progressive]
//! Prints only sizes, phases and hosts (never URLs with signatures or headers).
use std::sync::Arc;
use std::time::Duration;

use moviebox_android::{
    CoreConfig, DownloadControl, DownloadRequest, MediaKind, MovieBoxCore, StreamFormat,
    StreamQuery, provider_from_key,
};

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.len() < 6 {
        eprintln!(
            "usage: download_probe <provider> <id> <season> <episode> <out-dir> [pause-after-mb] [prefer]"
        );
        std::process::exit(2);
    }
    let provider = provider_from_key(args[1].clone()).expect("provider");
    let id = args[2].clone();
    let season: u32 = args[3].parse().unwrap();
    let episode: u32 = args[4].parse().unwrap();
    let out_dir = std::path::PathBuf::from(&args[5]);
    let pause_after = args.get(6).and_then(|s| s.parse::<u64>().ok()).unwrap_or(0) * 1_048_576;
    let prefer_dash = args.get(7).map(|s| s == "dash").unwrap_or(true);

    let root = out_dir.join("core-state");
    let core = MovieBoxCore::new(CoreConfig {
        config_dir: root.join("config").to_string_lossy().into(),
        data_dir: root.join("data").to_string_lossy().into(),
        cache_dir: root.join("cache").to_string_lossy().into(),
        file_logging: false,
    })
    .expect("core");

    let streams = futures::executor::block_on(core.streams(StreamQuery {
        provider,
        id: id.clone(),
        season,
        episode,
        title: "Probe".into(),
        sibling_ids: vec![],
        force_refresh: true,
    }))
    .expect("streams");
    for s in &streams {
        println!(
            "stream: {} | format {:?} | {:?}",
            s.label, s.format, s.filename
        );
    }
    let chosen = streams
        .iter()
        .find(|s| (s.format == StreamFormat::Dash) == prefer_dash)
        .or_else(|| streams.first())
        .expect("a stream");
    println!("chosen: {} ({:?})", chosen.label, chosen.format);

    let request = DownloadRequest {
        provider,
        id,
        title: "Probe Title".into(),
        kind: if season > 0 {
            MediaKind::Series
        } else {
            MediaKind::Movie
        },
        season,
        episode,
        release_filename: Some(chosen.filename.clone()),
        preferred_height: chosen.height,
        output_dir: out_dir.join("downloads").to_string_lossy().into(),
        subtitle_language: Some("en".into()),
        sibling_ids: vec![],
    };

    let run = |control: Arc<DownloadControl>, pause_at: u64| {
        let finished = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let watcher = {
            let control = Arc::clone(&control);
            let finished = Arc::clone(&finished);
            std::thread::spawn(move || {
                let mut last = 0;
                loop {
                    std::thread::sleep(Duration::from_millis(1000));
                    if finished.load(std::sync::atomic::Ordering::Relaxed) {
                        return;
                    }
                    let snap = control.snapshot();
                    if snap.downloaded_bytes != last {
                        println!(
                            "  {:?} {:.1}/{:.1} MB @ {:.2} MB/s",
                            snap.phase,
                            snap.downloaded_bytes as f64 / 1_048_576.0,
                            snap.total_bytes.unwrap_or(0) as f64 / 1_048_576.0,
                            snap.bytes_per_second / 1_048_576.0
                        );
                        last = snap.downloaded_bytes;
                    }
                    if pause_at > 0 && snap.downloaded_bytes >= pause_at {
                        control.request_pause();
                        return;
                    }
                    if matches!(snap.phase, moviebox_android::DownloadPhase::Finished) {
                        return;
                    }
                }
            })
        };
        let result =
            futures::executor::block_on(core.download(request.clone(), Arc::clone(&control)));
        finished.store(true, std::sync::atomic::Ordering::Relaxed);
        let _ = watcher.join();
        result
    };

    let started = std::time::Instant::now();
    let first = run(DownloadControl::new(), pause_after).expect("first run");
    println!(
        "first run: completed={} bytes={} file={}",
        first.completed, first.bytes, first.file_path
    );
    let result = if first.completed {
        first
    } else {
        println!("resuming…");
        let second = run(DownloadControl::new(), 0).expect("resume run");
        println!(
            "second run: completed={} bytes={}",
            second.completed, second.bytes
        );
        second
    };
    println!(
        "done in {:.1}s: {} ({} bytes), subtitle: {:?}",
        started.elapsed().as_secs_f64(),
        result.file_path,
        result.bytes,
        result.subtitle_path
    );
}
