use moviebox_tui::web::{WebOptions, run};

#[cfg(not(target_os = "android"))]
#[global_allocator]
static GLOBAL: mimalloc::MiMalloc = mimalloc::MiMalloc;

#[tokio::main]
async fn main() {
    let args: Vec<String> = std::env::args().collect();

    // Internal mode: the web server spawns itself as a stream-proxy sidecar.
    // Keep this in sync with `proxy::spawn_sidecar`.
    if args.get(1).map(String::as_str) == Some("--proxy-for-vlc") {
        let target = args.get(2).cloned().unwrap_or_default();
        let subtitle = args
            .get(3)
            .filter(|value| !value.is_empty())
            .cloned();
        let max_height = args.get(4).and_then(|value| value.parse::<u64>().ok());
        moviebox_tui::proxy::run_sidecar(target, subtitle, max_height).await;
        return;
    }

    let options = WebOptions::from_env();

    if let Err(err) = run(options).await {
        eprintln!("moviebox-web failed: {err}");
        std::process::exit(1);
    }
}
