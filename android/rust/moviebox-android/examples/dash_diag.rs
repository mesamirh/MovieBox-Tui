//! Diagnoses the tail of a DASH stream through the in-process relay (prints only statuses,
//! sizes and the manifest's timing attributes).
use std::time::{Duration, Instant};

use moviebox_android::{CoreConfig, MovieBoxCore, StreamFormat, StreamQuery, provider_from_key};

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let root = std::path::PathBuf::from(&a[5]);
    let core = MovieBoxCore::new(CoreConfig {
        config_dir: root.join("c").to_string_lossy().into(),
        data_dir: root.join("d").to_string_lossy().into(),
        cache_dir: root.join("k").to_string_lossy().into(),
        file_logging: false,
    })
    .unwrap();
    let streams = futures::executor::block_on(core.streams(StreamQuery {
        provider: provider_from_key(a[1].clone()).unwrap(),
        id: a[2].clone(),
        season: a[3].parse().unwrap(),
        episode: a[4].parse().unwrap(),
        title: "diag".into(),
        sibling_ids: vec![],
        force_refresh: true,
    }))
    .unwrap();
    let dash = streams
        .iter()
        .find(|s| s.format == StreamFormat::Dash)
        .unwrap();
    let session = futures::executor::block_on(core.open_playback(dash.handle.clone())).unwrap();
    let url = session.url();
    let rt = tokio::runtime::Runtime::new().unwrap();
    rt.block_on(async {
        let client = reqwest::Client::builder()
            .no_proxy()
            .timeout(Duration::from_secs(40))
            .build()
            .unwrap();
        let mpd = client.get(&url).send().await.unwrap().text().await.unwrap();
        for attr in [
            "mediaPresentationDuration",
            "duration=\"",
            "timescale",
            "startNumber",
        ] {
            if let Some(i) = mpd.find(attr) {
                println!(
                    "{}",
                    &mpd[i..(i + 60).min(mpd.len())].split('>').next().unwrap()
                );
            }
        }
        let base = url.rsplit_once('/').unwrap().0;
        for (rep, n) in [
            ("2", 699u32),
            ("2", 700),
            ("2", 701),
            ("2", 702),
            ("3", 1),
            ("3", 701),
        ] {
            let seg = format!("{base}/chunk-stream{rep}-{n:05}.m4s");
            let t = Instant::now();
            match client.get(&seg).send().await {
                Ok(r) => {
                    let status = r.status();
                    let len = r.bytes().await.map(|b| b.len()).unwrap_or(0);
                    println!(
                        "rep {rep} seg {n}: HTTP {status} {len} bytes in {:.1}s",
                        t.elapsed().as_secs_f64()
                    );
                }
                Err(e) => println!(
                    "rep {rep} seg {n}: error after {:.1}s (timeout={})",
                    t.elapsed().as_secs_f64(),
                    e.is_timeout()
                ),
            }
        }
    });
}
