use moviebox_tui::tui::app::App;

#[cfg(not(target_os = "android"))]
#[global_allocator]
static GLOBAL: mimalloc::MiMalloc = mimalloc::MiMalloc;

struct TerminalGuard;

fn restore_terminal() {
    if !moviebox_tui::config::is_termux_environment() {
        let _ = crossterm::execute!(
            std::io::stdout(),
            crossterm::event::PopKeyboardEnhancementFlags
        );
    }
    let _ = crossterm::execute!(
        std::io::stdout(),
        crossterm::cursor::SetCursorStyle::DefaultUserShape,
        crossterm::cursor::Show,
        crossterm::event::DisableMouseCapture,
        crossterm::event::DisableFocusChange,
        crossterm::event::DisableBracketedPaste,
        crossterm::terminal::LeaveAlternateScreen
    );
    let _ = crossterm::terminal::disable_raw_mode();
}

fn acquire_instance_lock() -> Option<std::fs::File> {
    let dir = moviebox_tui::config::data_dir()?;
    std::fs::create_dir_all(&dir).ok()?;
    let path = dir.join(".instance.lock");
    let file = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(&path)
        .ok()?;
    match file.try_lock() {
        Ok(()) => Some(file),
        Err(std::fs::TryLockError::WouldBlock) => {
            eprintln!(
                "moviebox-tui is already running (lock: {}). Quit the other instance first.",
                path.display()
            );
            std::process::exit(1);
        }
        Err(std::fs::TryLockError::Error(_)) => None,
    }
}

fn purge_stale_subtitles() {
    tokio::task::spawn_blocking(|| {
        let max_age = 24 * 60 * 60;
        let dirs = [
            moviebox_tui::config::cache_dir().join("subs"),
            std::env::temp_dir().join("moviebox-tui").join("subs"),
        ];

        for dir in dirs {
            if dir.exists()
                && let Ok(entries) = std::fs::read_dir(&dir)
            {
                for entry in entries.flatten() {
                    if let Ok(metadata) = entry.metadata()
                        && let Ok(modified) = metadata.modified()
                        && let Ok(elapsed) = modified.elapsed()
                        && elapsed.as_secs() > max_age
                    {
                        let _ = std::fs::remove_file(entry.path());
                    }
                }
            }
        }
    });
}

fn purge_stale_update_artifacts() {
    tokio::task::spawn_blocking(|| {
        if let Ok(current_exe) = std::env::current_exe() {
            moviebox_tui::updater::apply::cleanup_stale_update_artifacts(&current_exe);
        }
        moviebox_tui::download::sweep_stale_partials();
        if let Ok(entries) = std::fs::read_dir(std::env::temp_dir()) {
            for entry in entries.flatten() {
                let name = entry.file_name();
                if name.to_string_lossy().starts_with("moviebox_update_")
                    && entry.metadata().and_then(|m| m.modified()).is_ok_and(|t| {
                        t.elapsed()
                            .is_ok_and(|d| d >= std::time::Duration::from_secs(24 * 3600))
                    })
                {
                    let _ = std::fs::remove_dir_all(entry.path());
                }
            }
        }
    });
}

impl Drop for TerminalGuard {
    fn drop(&mut self) {
        restore_terminal();
    }
}

enum Cli {
    Help,
    Version,
    Doctor,
    Proxy {
        target_url: String,
        sub_url: Option<String>,
        max_height: Option<u64>,
    },
    Run,
}

fn parse_cli(args: &[String]) -> Result<Cli, String> {
    let i = 1;
    if i < args.len() {
        match args[i].as_str() {
            "--proxy-for-vlc" => {
                let target_url = args
                    .get(i + 1)
                    .filter(|s| s.contains("://"))
                    .cloned()
                    .ok_or_else(|| "--proxy-for-vlc requires a target URL argument".to_string())?;
                if let Some(extra) = args.get(i + 4) {
                    return Err(format!("unexpected argument: {extra}"));
                }
                let sub_url = args.get(i + 2).cloned().filter(|s| !s.is_empty());
                let max_height = args
                    .get(i + 3)
                    .and_then(|s| s.parse::<u64>().ok())
                    .filter(|&h| h > 0);
                return Ok(Cli::Proxy {
                    target_url,
                    sub_url,
                    max_height,
                });
            }
            "-h" | "--help" => {
                if let Some(extra) = args.get(i + 1) {
                    return Err(format!("unexpected argument: {extra}"));
                }
                return Ok(Cli::Help);
            }
            "--doctor" => {
                if let Some(extra) = args.get(i + 1) {
                    return Err(format!("unexpected argument: {extra}"));
                }
                return Ok(Cli::Doctor);
            }
            "-v" | "-V" | "--version" => {
                if let Some(extra) = args.get(i + 1) {
                    return Err(format!("unexpected argument: {extra}"));
                }
                return Ok(Cli::Version);
            }
            other => return Err(format!("unknown argument: {other}")),
        }
    }
    Ok(Cli::Run)
}

const USAGE_HINT: &str = "Usage: moviebox-tui [--help|--version|--doctor]";

fn run_doctor() {
    println!("moviebox-tui {} --doctor", env!("CARGO_PKG_VERSION"));
    println!(
        "os/arch: {} / {}",
        std::env::consts::OS,
        std::env::consts::ARCH
    );
    println!("termux: {}", moviebox_tui::config::is_termux_environment());
    let probe = |label: &str, dir: std::path::PathBuf| {
        let (exists, writable) = match std::fs::metadata(&dir) {
            Ok(m) => (true, !m.permissions().readonly()),
            Err(_) => (false, false),
        };
        println!(
            "{label}: {} (exists={exists} writable={writable})",
            dir.display()
        );
    };
    if let Some(dir) = moviebox_tui::config::config_dir() {
        probe("config_dir", dir);
    }
    if let Some(dir) = moviebox_tui::config::data_dir() {
        probe("data_dir", dir);
    }
    probe("cache_dir", moviebox_tui::config::cache_dir());
    probe("logs_dir", moviebox_tui::config::logs_dir());
    println!("log_file: {}", moviebox_tui::logging::display_path());
    let players = moviebox_tui::player::detect();
    if players.is_empty() {
        println!("players: none detected (install mpv or vlc)");
    } else {
        let names: Vec<&str> = players.iter().map(|p| p.label()).collect();
        println!("players: {}", names.join(", "));
    }
    for var in [
        "TERM",
        "TMUX",
        "NO_COLOR",
        "MOVIEBOX_IMAGE_PROTOCOL",
        "MOVIEBOX_NO_IMAGE",
        "MOVIEBOX_LOG",
    ] {
        let present = std::env::var(var).is_ok_and(|v| !v.is_empty());
        println!("env {var}={}", if present { "(set)" } else { "(unset)" });
    }
}

#[tokio::main]
async fn main() -> std::io::Result<()> {
    let args: Vec<String> = std::env::args().collect();
    match parse_cli(&args) {
        Err(e) => {
            eprintln!("error: {e}\n\n{USAGE_HINT}\nTry 'moviebox-tui --help'.");
            std::process::exit(2);
        }
        Ok(Cli::Proxy {
            target_url,
            sub_url,
            max_height,
        }) => {
            moviebox_tui::proxy::run_sidecar(target_url, sub_url, max_height).await;
            return Ok(());
        }
        Ok(Cli::Help) => {
            println!("moviebox-tui {}", env!("CARGO_PKG_VERSION"));
            println!("A terminal client for finding and streaming movies, TV shows, and anime.\n");
            println!("USAGE:");
            println!("    moviebox-tui [OPTIONS]\n");
            println!("OPTIONS:");
            println!("    -h, --help           Print help information");
            println!("    -v, -V, --version    Print version information");
            println!("        --doctor           Print diagnostics and exit\n");
            println!("ENVIRONMENT VARIABLES:");
            println!(
                "    MOVIEBOX_LOG            Log level (off, error, warn, info, debug, trace)"
            );
            println!(
                "    MOVIEBOX_THEME          Theme name (e.g. catppuccin, dracula, nord, etc.)"
            );
            println!("    MOVIEBOX_PLAYER         Preferred player (mpv, iina, vlc, android)");
            println!("    MOVIEBOX_MPV_PATH       Custom mpv binary path");
            println!("    MOVIEBOX_VLC_PATH       Custom vlc binary path");
            println!("    MOVIEBOX_IINA_PATH      Custom iina-cli binary path");
            println!("    MOVIEBOX_ANDROID_PLAYER_PATH Custom Android opener binary path");
            println!("    MOVIEBOX_FOURKHDHUB_URL Custom 4KHDHub base URL");
            println!("    MOVIEBOX_NO_IMAGE       Disable poster image queries (1/true)");
            println!(
                "    MOVIEBOX_IMAGE_PROTOCOL Force graphics protocol (kitty, sixel, iterm2, none)"
            );
            println!("    MOVIEBOX_CELL_SIZE      Override terminal cell size as WxH (e.g. 10x20)");
            println!("    MOVIEBOX_CONFIG_DIR     Config directory override");
            println!("    MOVIEBOX_DATA_DIR       Data directory override");
            println!("    MOVIEBOX_CACHE_DIR      Cache directory override");
            println!("    NO_COLOR                Disable colors and use basic terminal UI");
            return Ok(());
        }
        Ok(Cli::Version) => {
            println!("moviebox-tui {}", env!("CARGO_PKG_VERSION"));
            return Ok(());
        }
        Ok(Cli::Doctor) => {
            run_doctor();
            return Ok(());
        }
        Ok(Cli::Run) => {}
    }

    let _instance_lock = acquire_instance_lock();
    moviebox_tui::logging::init();

    std::panic::set_hook(Box::new(|info| {
        let backtrace = std::backtrace::Backtrace::capture();
        log::error!("panic: {info}\nbacktrace:\n{backtrace}");
        moviebox_tui::tui::state::kill_all_playback_processes();
        moviebox_tui::logging::flush();
        restore_terminal();
        eprintln!("{info}\n{backtrace}");
    }));

    let stdout = std::io::stdout();
    let backend = ratatui_crossterm::CrosstermBackend::new(std::io::BufWriter::with_capacity(
        262_144, stdout,
    ));
    let tty_err = |e: std::io::Error| {
        std::io::Error::new(
            e.kind(),
            format!("failed to initialize terminal (an interactive TTY is required): {e}"),
        )
    };
    let mut terminal = ratatui::Terminal::new(backend).map_err(tty_err)?;
    crossterm::terminal::enable_raw_mode().map_err(tty_err)?;
    let _guard = TerminalGuard;
    crossterm::execute!(
        std::io::stdout(),
        crossterm::terminal::EnterAlternateScreen,
        crossterm::event::EnableMouseCapture,
        crossterm::event::EnableFocusChange,
        crossterm::event::EnableBracketedPaste
    )
    .map_err(tty_err)?;
    if !moviebox_tui::config::is_termux_environment() {
        let _ = crossterm::execute!(
            std::io::stdout(),
            crossterm::event::PushKeyboardEnhancementFlags(
                crossterm::event::KeyboardEnhancementFlags::DISAMBIGUATE_ESCAPE_CODES
                    | crossterm::event::KeyboardEnhancementFlags::REPORT_EVENT_TYPES
            )
        );
    }

    moviebox_tui::cache::clean_old_cache_background();
    purge_stale_subtitles();
    purge_stale_update_artifacts();

    let mut app = App::new();
    let run_result = app.run(&mut terminal).await;
    if let Err(err) = run_result {
        log::error!("application error: {err}");
    }
    moviebox_tui::logging::flush();
    Ok(())
}
