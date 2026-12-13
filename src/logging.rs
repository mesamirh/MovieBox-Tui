use std::io::Write;
use std::sync::{LazyLock, Mutex, OnceLock};

static LOGGER: OnceLock<FileLogger> = OnceLock::new();
static HOME_DIR: LazyLock<Option<String>> =
    LazyLock::new(|| dirs::home_dir().and_then(|home| home.to_str().map(|home| home.to_string())));

const MAX_LOG_BYTES: u64 = 5 * 1024 * 1024;
const KEEP_ROTATED: usize = 3;

struct LogState {
    writer: Option<std::io::BufWriter<std::fs::File>>,
    size: u64,
    dir: std::path::PathBuf,
    basename: String,
}

struct FileLogger {
    level: log::LevelFilter,
    state: Mutex<LogState>,
}

impl FileLogger {
    fn current_path(state: &LogState) -> std::path::PathBuf {
        state.dir.join(format!("{}_rCURRENT.log", state.basename))
    }

    fn rotated_path(state: &LogState, index: usize) -> std::path::PathBuf {
        state
            .dir
            .join(format!("{}_r{index:05}.log", state.basename))
    }

    fn rotate(&self, state: &mut LogState) {
        if let Some(mut writer) = state.writer.take() {
            let _ = writer.flush();
            drop(writer);
        }
        for index in (1..KEEP_ROTATED).rev() {
            let from = Self::rotated_path(state, index - 1);
            let to = Self::rotated_path(state, index);
            let _ = std::fs::remove_file(&to);
            let _ = std::fs::rename(&from, &to);
        }
        let _ = std::fs::remove_file(Self::rotated_path(state, 0));
        let current = Self::current_path(state);
        let _ = std::fs::rename(&current, Self::rotated_path(state, 0));
        match std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&current)
        {
            Ok(file) => state.writer = Some(std::io::BufWriter::new(file)),
            Err(_) => state.writer = None,
        }
        state.size = 0;
    }
}

impl log::Log for FileLogger {
    fn enabled(&self, metadata: &log::Metadata<'_>) -> bool {
        metadata.level() <= self.level
    }

    fn log(&self, record: &log::Record<'_>) {
        if !self.enabled(record.metadata()) {
            return;
        }
        let line = format!(
            "[{}] {} {}: {}\n",
            format_timestamp(),
            record.level(),
            record.target(),
            record.args()
        );
        if let Ok(mut state) = self.state.lock() {
            if state.size > 0 && state.size + line.len() as u64 > MAX_LOG_BYTES {
                self.rotate(&mut state);
            }
            if let Some(writer) = state.writer.as_mut()
                && writer.write_all(line.as_bytes()).is_ok()
            {
                state.size += line.len() as u64;
            }
        }
    }

    fn flush(&self) {
        if let Ok(mut state) = self.state.lock()
            && let Some(writer) = state.writer.as_mut()
        {
            let _ = writer.flush();
        }
    }
}

fn format_timestamp() -> String {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default();
    let secs = now.as_secs() as i64;
    let millis = now.subsec_millis();
    let days = secs.div_euclid(86_400);
    let tod = secs.rem_euclid(86_400);
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let mut year = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    if month <= 2 {
        year += 1;
    }
    format!(
        "{year:04}-{month:02}-{day:02} {:02}:{:02}:{:02}.{millis:03}Z",
        tod / 3600,
        (tod % 3600) / 60,
        tod % 60
    )
}

fn parse_level(spec: &str) -> Option<log::LevelFilter> {
    let first = spec.trim().split(',').next().unwrap_or("").trim();
    let level_part = first
        .split('=')
        .next_back()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    match level_part.as_str() {
        "off" => Some(log::LevelFilter::Off),
        "error" => Some(log::LevelFilter::Error),
        "warn" => Some(log::LevelFilter::Warn),
        "info" => Some(log::LevelFilter::Info),
        "debug" => Some(log::LevelFilter::Debug),
        "trace" => Some(log::LevelFilter::Trace),
        _ => None,
    }
}

pub fn init() {
    let default_level = "info";
    let spec = std::env::var("MOVIEBOX_LOG")
        .ok()
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| default_level.to_string());

    let level = match parse_level(&spec) {
        Some(level) => level,
        None => {
            eprintln!(
                "[{}] invalid MOVIEBOX_LOG level '{}': using '{}'",
                crate::config::APP_NAME,
                spec,
                default_level
            );
            log::LevelFilter::Info
        }
    };

    let log_dir = crate::config::logs_dir();
    if let Err(error) = std::fs::create_dir_all(&log_dir) {
        eprintln!("[{}] logging unavailable: {error}", crate::config::APP_NAME);
        return;
    }
    let basename = crate::config::APP_NAME.to_string();
    let current = log_dir.join(format!("{basename}_rCURRENT.log"));
    let (writer, size) = match std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&current)
    {
        Ok(file) => {
            let size = file.metadata().map(|m| m.len()).unwrap_or(0);
            (std::io::BufWriter::new(file), size)
        }
        Err(error) => {
            eprintln!("[{}] logging unavailable: {error}", crate::config::APP_NAME);
            return;
        }
    };
    let logger = FileLogger {
        level,
        state: Mutex::new(LogState {
            writer: Some(writer),
            size,
            dir: log_dir,
            basename,
        }),
    };
    if LOGGER.set(logger).is_err() {
        return;
    }
    let Some(logger) = LOGGER.get() else { return };
    log::set_logger(logger).ok();
    log::set_max_level(logger.level);

    log::info!(
        "session started | {} {} | {} | log file: {}",
        crate::config::APP_NAME,
        env!("CARGO_PKG_VERSION"),
        std::env::consts::OS,
        display_path()
    );
}

pub fn flush() {
    use log::Log as _;
    if let Some(logger) = LOGGER.get() {
        logger.flush();
    }
}

pub fn log_file_path() -> std::path::PathBuf {
    crate::config::logs_dir().join(format!("{}_rCURRENT.log", crate::config::APP_NAME))
}

pub fn display_path() -> String {
    sanitize_path(log_file_path())
}

pub fn sanitize_path(path: impl AsRef<std::path::Path>) -> String {
    let raw = path.as_ref().to_string_lossy().into_owned();
    HOME_DIR
        .as_deref()
        .map(|home| raw.replacen(home, "~", 1))
        .unwrap_or(raw)
}

pub fn sanitize_url(raw: &str) -> String {
    match url::Url::parse(raw) {
        Ok(parsed) => {
            let host = parsed.host_str().unwrap_or("unknown");
            let scheme = parsed.scheme();
            if host.is_empty() {
                "[redacted]".to_string()
            } else if let Some(port) = parsed.port() {
                format!("{scheme}://{host}:{port}")
            } else {
                format!("{scheme}://{host}")
            }
        }
        Err(_) => {
            let lower = raw.to_ascii_lowercase();
            if let Some(idx) = lower.find("://") {
                let scheme = &raw[..idx];
                let rest = &raw[idx + 3..];
                let host_end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
                let mut host = &rest[..host_end];
                if let Some(at_idx) = host.rfind('@') {
                    host = &host[at_idx + 1..];
                }
                if host.is_empty() {
                    "[redacted]".to_string()
                } else {
                    format!("{scheme}://{host}")
                }
            } else {
                "[redacted]".to_string()
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_sanitize_url_valid() {
        assert_eq!(
            sanitize_url("https://example.com/path?token=secret#hash"),
            "https://example.com"
        );
        assert_eq!(
            sanitize_url("http://custom.tv:8080/live/user/pass/123.m3u8"),
            "http://custom.tv:8080"
        );
    }

    #[test]
    fn test_sanitize_url_with_credentials() {
        assert_eq!(
            sanitize_url("https://user:pass@example.com/feed"),
            "https://example.com"
        );
        assert_eq!(
            sanitize_url("http://admin:secret@stream.local:8000/live.ts"),
            "http://stream.local:8000"
        );
    }

    #[test]
    fn test_parse_level() {
        assert_eq!(parse_level("info"), Some(log::LevelFilter::Info));
        assert_eq!(parse_level("DEBUG"), Some(log::LevelFilter::Debug));
        assert_eq!(parse_level("off"), Some(log::LevelFilter::Off));
        assert_eq!(parse_level("bogus"), None);
        assert_eq!(parse_level("warn,foo=trace"), Some(log::LevelFilter::Warn));
    }

    #[test]
    fn test_format_timestamp_shape() {
        let ts = format_timestamp();
        assert_eq!(ts.len(), 24, "unexpected timestamp: {ts}");
        assert!(ts.ends_with('Z'));
        assert_eq!(&ts[4..5], "-");
    }

    #[test]
    fn test_rotate_moves_current_to_numbered() {
        let dir = std::env::temp_dir().join(format!(
            "mbx_log_rotate_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).expect("create dir");
        let current = dir.join("moviebox-tui_rCURRENT.log");
        std::fs::write(&current, b"hello").expect("seed log");
        let logger = FileLogger {
            level: log::LevelFilter::Info,
            state: Mutex::new(LogState {
                writer: Some(std::io::BufWriter::new(
                    std::fs::OpenOptions::new()
                        .append(true)
                        .open(&current)
                        .expect("open log"),
                )),
                size: 5,
                dir: dir.clone(),
                basename: "moviebox-tui".to_string(),
            }),
        };
        {
            let mut state = logger.state.lock().expect("lock");
            logger.rotate(&mut state);
        }
        assert_eq!(
            std::fs::read(dir.join("moviebox-tui_r00000.log")).expect("rotated exists"),
            b"hello"
        );
        assert_eq!(std::fs::read(&current).expect("current exists").len(), 0);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_sanitize_url_invalid() {
        assert_eq!(sanitize_url("not_a_url"), "[redacted]");
        assert_eq!(sanitize_url(""), "[redacted]");
    }
}
