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
        crossterm::terminal::SetTitle(""),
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
    Update,
    Web,
    Uninstall {
        purge: bool,
        yes: bool,
    },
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
            "update" => {
                if let Some(extra) = args.get(i + 1) {
                    return Err(format!("unexpected argument: {extra}"));
                }
                return Ok(Cli::Update);
            }
            "web" => {
                if let Some(extra) = args.get(i + 1) {
                    return Err(format!("unexpected argument: {extra}"));
                }
                return Ok(Cli::Web);
            }
            "uninstall" => {
                let (mut purge, mut yes) = (false, false);
                for extra in &args[i + 1..] {
                    match extra.as_str() {
                        "--purge" => purge = true,
                        "--yes" | "-y" => yes = true,
                        other => return Err(format!("unexpected argument: {other}")),
                    }
                }
                return Ok(Cli::Uninstall { purge, yes });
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

const USAGE_HINT: &str =
    "Usage: moviebox-tui [--help|--version|--doctor|update|web|uninstall [--purge] [--yes]]";

fn find_web_source_root() -> Option<std::path::PathBuf> {
    if let Some(root) = std::env::var_os("MOVIEBOX_SOURCE_ROOT") {
        let root = std::path::PathBuf::from(root);
        if root.join("web").join("package.json").is_file() && root.join("Cargo.toml").is_file() {
            return Some(root);
        }
    }

    let mut candidates = Vec::new();
    if let Ok(cwd) = std::env::current_dir() {
        candidates.push(cwd);
    }
    if let Ok(exe) = std::env::current_exe()
        && let Some(parent) = exe.parent()
    {
        candidates.push(parent.to_path_buf());
    }

    for start in candidates {
        for dir in start.ancestors() {
            if dir.join("web").join("package.json").is_file() && dir.join("Cargo.toml").is_file() {
                return Some(dir.to_path_buf());
            }
        }
    }
    None
}

fn run_command(command: &str, args: &[&str], cwd: &std::path::Path) -> std::io::Result<()> {
    let status = if cfg!(windows) {
        std::process::Command::new("cmd")
            .arg("/C")
            .arg(command)
            .args(args)
            .current_dir(cwd)
            .status()?
    } else {
        std::process::Command::new(command)
            .args(args)
            .current_dir(cwd)
            .status()?
    };
    if status.success() {
        Ok(())
    } else {
        Err(std::io::Error::other(format!(
            "{command} failed with status {status}"
        )))
    }
}

fn open_local_url(url: &str) {
    if cfg!(windows) {
        let _ = std::process::Command::new("cmd")
            .args(["/C", "start", "", url])
            .spawn();
    } else if cfg!(target_os = "macos") {
        let _ = std::process::Command::new("open").arg(url).spawn();
    } else {
        let _ = std::process::Command::new("xdg-open").arg(url).spawn();
    }
}

fn run_web() -> std::io::Result<()> {
    let root = find_web_source_root().ok_or_else(|| {
        std::io::Error::new(
            std::io::ErrorKind::NotFound,
            "MovieBox web source not found. Run from a checkout, or set MOVIEBOX_SOURCE_ROOT.",
        )
    })?;
    let web = root.join("web");

    println!("Building MovieBox web frontend...");
    run_command(
        if cfg!(windows) { "npm.cmd" } else { "npm" },
        &["run", "build"],
        &web,
    )?;

    println!("Building moviebox-web...");
    run_command(
        if cfg!(windows) { "cargo.exe" } else { "cargo" },
        &["build", "--no-default-features", "--bin", "moviebox-web"],
        &root,
    )?;

    let exe = root.join("target").join("debug").join(if cfg!(windows) {
        "moviebox-web.exe"
    } else {
        "moviebox-web"
    });
    if !exe.is_file() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::NotFound,
            format!("built server not found at {}", exe.display()),
        ));
    }

    let local = ".local";
    let config = root.join(local).join("config");
    let data = root.join(local).join("data");
    let cache = root.join(local).join("cache");
    let bind = "127.0.0.1:8787";
    println!("Starting MovieBox web at http://{bind}");
    open_local_url(&format!("http://{bind}/"));

    std::process::Command::new(exe)
        .current_dir(&root)
        .env("MOVIEBOX_WEB_BIND", bind)
        .env("MOVIEBOX_WEB_STATIC_DIR", web.join("dist"))
        .env("MOVIEBOX_CONFIG_DIR", config)
        .env("MOVIEBOX_DATA_DIR", data)
        .env("MOVIEBOX_CACHE_DIR", cache)
        .status()?;
    Ok(())
}

async fn run_update() -> bool {
    use std::io::Write as _;
    moviebox_tui::updater::reset_update_cancel();
    let current = env!("CARGO_PKG_VERSION");
    let release = match moviebox_tui::updater::check_release(current).await {
        Ok(Some(release)) => release,
        Ok(None) => {
            println!("moviebox-tui {current} is already up to date.");
            return true;
        }
        Err(e) => {
            eprintln!("update check failed: {e}");
            return false;
        }
    };
    println!("Updating to v{}...", release.version);
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<String>();
    let printer = tokio::spawn(async move {
        while let Some(msg) = rx.recv().await {
            if msg.contains('%') {
                eprint!("\r{msg}   ");
                let _ = std::io::stderr().flush();
            } else {
                eprintln!("\n{msg}");
            }
        }
    });
    let outcome =
        moviebox_tui::updater::perform_self_update_with_relaunch(&release, Some(&tx), false).await;
    drop(tx);
    let _ = printer.await;
    match outcome {
        Ok(moviebox_tui::updater::SelfUpdateOutcome::Success) => {
            println!("\nUpdated to v{} successfully.", release.version);
            true
        }
        Ok(moviebox_tui::updater::SelfUpdateOutcome::RequiresManualUpgrade(msg)) => {
            println!("{msg}");
            false
        }
        Err(e) => {
            eprintln!("\nupdate failed: {e}");
            false
        }
    }
}

fn remove_path_entries(dir: &std::path::Path) {
    #[cfg(not(windows))]
    {
        use std::io::Write as _;
        let Some(home) = std::env::var_os("HOME").map(std::path::PathBuf::from) else {
            return;
        };
        let dir_str = dir.to_string_lossy();
        let bash_line = format!("export PATH=\"{dir_str}:$PATH\"");
        let fish_lines = [
            format!("fish_add_path {dir_str}"),
            format!("fish_add_path '{dir_str}'"),
        ];
        let candidates: [(std::path::PathBuf, Vec<String>); 4] = [
            (home.join(".zshrc"), vec![bash_line.clone()]),
            (home.join(".bashrc"), vec![bash_line.clone()]),
            (home.join(".bash_profile"), vec![bash_line]),
            (home.join(".config/fish/config.fish"), fish_lines.to_vec()),
        ];
        for (rc, patterns) in candidates {
            let Ok(content) = std::fs::read_to_string(&rc) else {
                continue;
            };
            let kept: Vec<&str> = content
                .lines()
                .filter(|line| {
                    let line = line.trim();
                    !patterns.iter().any(|p| p == line)
                })
                .collect();
            if kept.len() != content.lines().count()
                && std::fs::write(&rc, {
                    let mut out = kept.join("\n");
                    if !out.is_empty() {
                        out.push('\n');
                    }
                    out
                })
                .is_ok()
            {
                println!("Removed PATH entry from {}", rc.display());
            }
        }
        let _ = std::io::stdout().flush();
    }
    #[cfg(windows)]
    {
        let _ = dir;
        println!("Note: remove the install directory from your User PATH manually if present.");
    }
}

#[cfg(windows)]
fn spawn_windows_uninstall_helper(exe: &std::path::Path) -> Result<(), String> {
    use std::os::windows::process::CommandExt;
    let pid = std::process::id();
    let helper = exe.with_file_name("moviebox_uninstall_helper.bat");
    let mut lines = moviebox_tui::updater::apply::wait_for_pid_lines(pid);
    lines.extend([
        "set /a attempts=0".to_string(),
        ":del_loop".to_string(),
        "del /f /q \"%MB_EXE%\" >NUL 2>&1".to_string(),
        "if exist \"%MB_EXE%\" (".to_string(),
        "    set /a attempts+=1".to_string(),
        "    if %attempts% LSS 10 (".to_string(),
        "        %SystemRoot%\\System32\\ping.exe -n 2 127.0.0.1 >NUL".to_string(),
        "        goto del_loop".to_string(),
        "    )".to_string(),
        ")".to_string(),
        "del /f /q \"%MB_EXE%.old\" >NUL 2>&1".to_string(),
        "del \"%~f0\"".to_string(),
    ]);
    let body = lines.join("\r\n");
    std::fs::write(&helper, body).map_err(|e| format!("failed to write uninstall helper: {e}"))?;
    std::process::Command::new("cmd.exe")
        .arg("/D")
        .arg("/C")
        .raw_arg(format!("\"{}\"", helper.display()))
        .env("MB_EXE", exe)
        .creation_flags(moviebox_tui::player::CREATE_NO_WINDOW)
        .spawn()
        .map_err(|e| format!("failed to spawn uninstall helper: {e}"))?;
    Ok(())
}

fn run_uninstall(purge: bool, yes: bool) -> bool {
    use std::io::{IsTerminal as _, Write as _};
    let Ok(exe) = std::env::current_exe() else {
        eprintln!("error: cannot locate current executable");
        return false;
    };
    let env_kind = moviebox_tui::updater::detect_environment(&exe);
    match env_kind {
        moviebox_tui::updater::InstallationEnvironment::Homebrew
        | moviebox_tui::updater::InstallationEnvironment::Scoop => {
            if let Some(instruction) = env_kind.upgrade_instruction() {
                println!("This installation is managed by your package manager.");
                println!("{instruction}");
                println!("Uninstall with that manager instead (e.g. brew/scoop/cargo uninstall).");
            }
            return false;
        }
        moviebox_tui::updater::InstallationEnvironment::ReadOnly => {
            eprintln!(
                "error: cannot uninstall {} (directory is not writable)",
                exe.display()
            );
            return false;
        }
        moviebox_tui::updater::InstallationEnvironment::DirectReplace
        | moviebox_tui::updater::InstallationEnvironment::WindowsHelper
        | moviebox_tui::updater::InstallationEnvironment::Termux => {}
    }
    let interactive = std::io::stdin().is_terminal();
    if interactive && !yes {
        print!(
            "Uninstall moviebox-tui ({}){}? [y/N] ",
            exe.display(),
            if purge {
                " and delete all config/data/cache"
            } else {
                ""
            }
        );
        let _ = std::io::stdout().flush();
        let mut answer = String::new();
        if std::io::stdin().read_line(&mut answer).is_err()
            || !matches!(answer.trim(), "y" | "Y" | "yes" | "YES")
        {
            println!("Aborted. No changes made.");
            return false;
        }
    } else if !yes {
        eprintln!("error: non-interactive uninstall requires --yes");
        return false;
    }

    if purge {
        let mut dirs: Vec<std::path::PathBuf> = [
            moviebox_tui::config::config_dir(),
            moviebox_tui::config::data_dir(),
            Some(moviebox_tui::config::cache_dir()),
            Some(moviebox_tui::config::logs_dir()),
        ]
        .into_iter()
        .flatten()
        .collect();
        dirs.sort();
        dirs.dedup();
        for dir in dirs {
            if dir.file_name().is_some_and(|n| n == "moviebox-tui") && dir.exists() {
                let _ = std::fs::remove_dir_all(&dir);
                println!("Purged {}", dir.display());
            }
        }
    }

    moviebox_tui::updater::apply::cleanup_stale_update_artifacts(&exe);
    if let Some(dir) = exe.parent() {
        remove_path_entries(dir);
    }

    #[cfg(windows)]
    {
        match spawn_windows_uninstall_helper(&exe) {
            Ok(()) => {
                println!("Uninstall scheduled; moviebox-tui will be removed as it exits.");
                return true;
            }
            Err(e) => {
                eprintln!("uninstall failed: {e}");
                return false;
            }
        }
    }
    #[cfg(not(windows))]
    {
        match std::fs::remove_file(&exe) {
            Ok(()) => {
                println!("Uninstalled moviebox-tui.");
                true
            }
            Err(e) => {
                eprintln!("failed to remove {}: {e}", exe.display());
                false
            }
        }
    }
}

fn run_doctor() {
    println!("moviebox-tui {} --doctor", env!("CARGO_PKG_VERSION"));
    println!(
        "os/arch: {} / {}",
        std::env::consts::OS,
        std::env::consts::ARCH
    );
    println!("termux: {}", moviebox_tui::config::is_termux_environment());
    if let Ok(exe) = std::env::current_exe() {
        let env_kind = moviebox_tui::updater::detect_environment(&exe);
        println!("install_env: {env_kind:?}");
        if let Some(instruction) = env_kind.upgrade_instruction() {
            println!("update_via: {instruction}");
        }
    }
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
            println!("    moviebox-tui [OPTIONS]");
            println!("    moviebox-tui <COMMAND>\n");
            println!("COMMANDS:");
            println!("    update             Check for, download, and install the latest release");
            println!("    web                Build and start the browser interface at localhost");
            println!("    uninstall          Remove this binary [--purge] [--yes]\n");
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
        Ok(Cli::Update) => {
            if !run_update().await {
                std::process::exit(1);
            }
            return Ok(());
        }
        Ok(Cli::Web) => {
            if let Err(error) = run_web() {
                eprintln!("failed to start MovieBox web: {error}");
                std::process::exit(1);
            }
            return Ok(());
        }
        Ok(Cli::Uninstall { purge, yes }) => {
            if !run_uninstall(purge, yes) {
                std::process::exit(1);
            }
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
    crossterm::terminal::enable_raw_mode().map_err(tty_err)?;
    let _guard = TerminalGuard;
    let mut terminal = ratatui::Terminal::new(backend).map_err(tty_err)?;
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

#[cfg(test)]
mod tests {
    use super::*;

    fn args(list: &[&str]) -> Vec<String> {
        std::iter::once("moviebox-tui".to_string())
            .chain(list.iter().map(|s| s.to_string()))
            .collect()
    }

    #[test]
    fn parse_update_and_uninstall() {
        assert!(matches!(parse_cli(&args(&["update"])), Ok(Cli::Update)));
        assert!(matches!(parse_cli(&args(&["web"])), Ok(Cli::Web)));
        assert!(parse_cli(&args(&["update", "now"])).is_err());
        assert!(matches!(
            parse_cli(&args(&["uninstall"])),
            Ok(Cli::Uninstall {
                purge: false,
                yes: false
            })
        ));
        assert!(matches!(
            parse_cli(&args(&["uninstall", "--purge", "--yes"])),
            Ok(Cli::Uninstall {
                purge: true,
                yes: true
            })
        ));
        assert!(parse_cli(&args(&["uninstall", "--bogus"])).is_err());
    }
}
