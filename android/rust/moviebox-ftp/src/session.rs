//! A logged-in FTP control connection with the policies this project relies on:
//!
//! - connects only to the configured host (A/AAAA records of that name, which may be a
//!   local-DNS or private address);
//! - passive mode only: EPSV first, falling back to PASV with the *control connection's*
//!   peer address (the address inside a PASV reply is ignored, so a server cannot redirect
//!   data connections elsewhere);
//! - binary transfers, optional explicit TLS with certificate pinning, UTF-8 or Latin-1
//!   file names;
//! - every network step bounded by the configured timeout.
use std::time::Duration;

use suppaftp::list::{File, ListParser};
use suppaftp::tokio::{AsyncRustlsConnector, AsyncRustlsFtpStream};
use suppaftp::types::FileType;
use suppaftp::{FtpError, Mode};

use crate::config::{FtpConfig, ServerEncoding};
use crate::error::FtpSourceError;

pub(crate) type TransferStream =
    suppaftp::tokio::TransferStream<suppaftp::tokio::AsyncRustlsStream>;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Capabilities {
    /// `REST STREAM`: transfers can start at an offset (seeking, resuming).
    pub rest: bool,
    pub mlsd: bool,
    pub utf8: bool,
    pub size: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoteEntry {
    pub name: String,
    pub path: String,
    pub is_dir: bool,
    pub size: Option<u64>,
    pub modified_secs: Option<i64>,
}

/// ISO-8859-1 file names for legacy servers.
#[derive(Debug, Clone, Copy)]
struct Latin1;

impl suppaftp::Encoding for Latin1 {
    fn decode(&self, bytes: &[u8]) -> String {
        bytes.iter().map(|&b| b as char).collect()
    }

    fn encode(&self, text: &str) -> std::io::Result<Vec<u8>> {
        text.chars()
            .map(|c| {
                u8::try_from(u32::from(c)).map_err(|_| {
                    std::io::Error::new(
                        std::io::ErrorKind::InvalidInput,
                        "character not representable in Latin-1",
                    )
                })
            })
            .collect()
    }
}

pub struct FtpSession {
    stream: AsyncRustlsFtpStream,
    timeout: Duration,
    passive_fallback_used: bool,
    pub capabilities: Capabilities,
    pub welcome: Option<String>,
    pub tls_active: bool,
}

async fn bounded<T>(
    timeout: Duration,
    future: impl std::future::Future<Output = Result<T, FtpError>>,
    context: &str,
) -> Result<T, FtpSourceError> {
    match tokio::time::timeout(timeout, future).await {
        Ok(result) => result.map_err(|e| FtpSourceError::from_ftp(e, context)),
        Err(_) => Err(FtpSourceError::Timeout),
    }
}

impl FtpSession {
    pub async fn connect(config: &FtpConfig) -> Result<Self, FtpSourceError> {
        config.validate()?;
        let timeout = config.connect_timeout.max(Duration::from_secs(2));
        let host = config.host.trim().to_string();
        let addrs: Vec<std::net::SocketAddr> = tokio::time::timeout(
            timeout,
            tokio::net::lookup_host((host.as_str(), config.port)),
        )
        .await
        .map_err(|_| FtpSourceError::Timeout)?
        .map_err(|_| FtpSourceError::Connect("the host name could not be resolved".to_string()))?
        .collect();
        if addrs.is_empty() {
            return Err(FtpSourceError::Connect(
                "the host name could not be resolved".to_string(),
            ));
        }

        let mut last_error = FtpSourceError::Connect("no address answered".to_string());
        let mut connected = None;
        for addr in addrs.into_iter().take(4) {
            match AsyncRustlsFtpStream::connect_timeout(addr, timeout).await {
                Ok(stream) => {
                    connected = Some(stream);
                    break;
                }
                Err(e) => last_error = FtpSourceError::from_ftp(e, "connect"),
            }
        }
        let mut stream = connected.ok_or(last_error)?;
        stream.set_mode(Mode::ExtendedPassive);
        stream.set_passive_nat_workaround(true);
        let welcome = stream
            .get_welcome_msg()
            .map(|m| m.trim().chars().take(300).collect());

        if config.tls {
            let (connector, seen) = crate::tls::connector(config.pinned_cert_sha256.as_deref())
                .map_err(FtpSourceError::Tls)?;
            match tokio::time::timeout(
                timeout,
                stream.into_secure(AsyncRustlsConnector::from(connector), &host),
            )
            .await
            {
                Ok(Ok(secured)) => stream = secured,
                Ok(Err(FtpError::SecureError(message))) => {
                    let presented = seen.lock().ok().and_then(|s| s.clone());
                    let lower = message.to_ascii_lowercase();
                    return Err(
                        if lower.contains("certificate")
                            || lower.contains("verif")
                            || presented.is_some()
                        {
                            FtpSourceError::UntrustedCertificate { sha256: presented }
                        } else {
                            FtpSourceError::Tls(message)
                        },
                    );
                }
                Ok(Err(e)) => return Err(FtpSourceError::from_ftp(e, "AUTH TLS")),
                Err(_) => return Err(FtpSourceError::Timeout),
            }
        }

        bounded(
            timeout,
            stream.login(config.login_user(), config.login_password()),
            "login",
        )
        .await
        .map_err(|e| match e {
            FtpSourceError::Server(_) => FtpSourceError::Authentication,
            other => other,
        })?;

        if config.encoding == ServerEncoding::Latin1 {
            stream.set_encoding(Latin1).await;
        }
        let features = tokio::time::timeout(timeout, stream.feat())
            .await
            .ok()
            .and_then(Result::ok)
            .unwrap_or_default();
        let has = |key: &str| features.keys().any(|k| k.eq_ignore_ascii_case(key));
        let capabilities = Capabilities {
            rest: features.iter().any(|(k, v)| {
                k.eq_ignore_ascii_case("REST")
                    && v.as_deref()
                        .is_none_or(|v| v.to_ascii_uppercase().contains("STREAM"))
            }),
            mlsd: has("MLST") || has("MLSD"),
            utf8: has("UTF8"),
            size: has("SIZE"),
        };
        if capabilities.utf8 && config.encoding == ServerEncoding::Utf8 {
            let _ = tokio::time::timeout(timeout, stream.opts("UTF8", Some("ON"))).await;
        }
        bounded(timeout, stream.transfer_type(FileType::Binary), "TYPE I").await?;

        Ok(FtpSession {
            stream,
            timeout,
            passive_fallback_used: false,
            capabilities,
            welcome,
            tls_active: config.tls,
        })
    }

    /// Current working directory (the account's home after login).
    pub async fn pwd(&mut self) -> Result<String, FtpSourceError> {
        bounded(self.timeout, self.stream.pwd(), "PWD").await
    }

    /// Lists a directory, preferring machine-readable MLSD.
    pub async fn list(&mut self, dir: &str) -> Result<Vec<RemoteEntry>, FtpSourceError> {
        let lines = if self.capabilities.mlsd {
            match self.data_command(DataOp::Mlsd(dir.to_string())).await {
                Ok(lines) => Some((lines, true)),
                Err(FtpSourceError::Server(_)) => None,
                Err(e) => return Err(e),
            }
        } else {
            None
        };
        let (lines, machine) = match lines {
            Some(found) => found,
            None => (
                self.data_command(DataOp::List(dir.to_string())).await?,
                false,
            ),
        };
        let mut entries: Vec<RemoteEntry> = lines
            .iter()
            .filter_map(|line| parse_listing_line(line, machine))
            .filter(|f| f.name() != "." && f.name() != ".." && !f.name().is_empty())
            .map(|f| {
                let name = f.name().rsplit('/').next().unwrap_or(f.name()).to_string();
                let is_dir = f.is_directory()
                    || (f.is_symlink() && !crate::classify::has_media_extension(&name));
                RemoteEntry {
                    path: join_path(dir, &name),
                    size: (!is_dir).then_some(f.size() as u64),
                    modified_secs: f
                        .modified()
                        .duration_since(std::time::UNIX_EPOCH)
                        .ok()
                        .map(|d| d.as_secs() as i64)
                        .filter(|&s| s > 0),
                    is_dir,
                    name,
                }
            })
            .collect();
        entries.sort_by(|a, b| {
            b.is_dir
                .cmp(&a.is_dir)
                .then_with(|| natural_cmp(&a.name, &b.name))
        });
        Ok(entries)
    }

    pub async fn size(&mut self, path: &str) -> Result<Option<u64>, FtpSourceError> {
        match bounded(self.timeout, self.stream.size(path), path).await {
            Ok(size) => Ok(Some(size as u64)),
            Err(FtpSourceError::NotFound(p)) => Err(FtpSourceError::NotFound(p)),
            Err(FtpSourceError::PermissionDenied) => Err(FtpSourceError::PermissionDenied),
            Err(_) => Ok(None),
        }
    }

    /// Starts downloading `path` from `offset`. Offsets above zero need `REST STREAM`.
    pub(crate) async fn open_read(
        &mut self,
        path: &str,
        offset: u64,
    ) -> Result<TransferStream, FtpSourceError> {
        if offset > 0 && !self.capabilities.rest {
            return Err(FtpSourceError::ResumeUnsupported);
        }
        match self.retr(path, offset).await {
            Err(FtpSourceError::Server(_) | FtpSourceError::DataConnection)
                if !self.passive_fallback_used =>
            {
                self.use_pasv();
                self.retr(path, offset).await
            }
            other => other,
        }
    }

    async fn retr(&mut self, path: &str, offset: u64) -> Result<TransferStream, FtpSourceError> {
        if offset > 0 {
            let offset = usize::try_from(offset).map_err(|_| FtpSourceError::ResumeUnsupported)?;
            bounded(self.timeout, self.stream.resume_transfer(offset), "REST").await?;
        }
        bounded(self.timeout, self.stream.retr_as_stream(path), path).await
    }

    /// Completes a transfer that was read to the end (consumes the 226 reply).
    pub(crate) async fn finish_read(
        &mut self,
        transfer: TransferStream,
    ) -> Result<(), FtpSourceError> {
        bounded(self.timeout, transfer.finish(), "transfer completion").await
    }

    pub async fn quit(mut self) {
        let _ = tokio::time::timeout(Duration::from_secs(2), self.stream.quit()).await;
    }

    fn use_pasv(&mut self) {
        self.stream.set_mode(Mode::Passive);
        self.stream.set_passive_nat_workaround(true);
        self.passive_fallback_used = true;
    }

    async fn data_command(&mut self, op: DataOp) -> Result<Vec<String>, FtpSourceError> {
        match self.run_data_op(&op).await {
            Err(FtpSourceError::Server(_) | FtpSourceError::DataConnection)
                if !self.passive_fallback_used =>
            {
                self.use_pasv();
                self.run_data_op(&op).await
            }
            other => other,
        }
    }

    async fn run_data_op(&mut self, op: &DataOp) -> Result<Vec<String>, FtpSourceError> {
        let timeout = self.timeout * 3;
        match op {
            DataOp::Mlsd(dir) => bounded(timeout, self.stream.mlsd(Some(dir)), dir).await,
            DataOp::List(dir) => bounded(timeout, self.stream.list(Some(dir)), dir).await,
        }
    }
}

enum DataOp {
    Mlsd(String),
    List(String),
}

fn parse_listing_line(line: &str, machine: bool) -> Option<File> {
    let line = line.trim_end_matches(['\r', '\n']);
    if line.is_empty() || line.starts_with("total ") {
        return None;
    }
    if machine {
        ListParser::parse_mlsd(line).ok()
    } else {
        ListParser::parse_posix(line)
            .or_else(|_| ListParser::parse_dos(line))
            .ok()
    }
}

pub(crate) fn join_path(dir: &str, name: &str) -> String {
    if dir.ends_with('/') {
        format!("{dir}{name}")
    } else {
        format!("{dir}/{name}")
    }
}

/// Orders "Episode 2" before "Episode 10".
pub(crate) fn natural_cmp(a: &str, b: &str) -> std::cmp::Ordering {
    let (mut ai, mut bi) = (a.chars().peekable(), b.chars().peekable());
    loop {
        match (ai.peek().copied(), bi.peek().copied()) {
            (None, None) => return std::cmp::Ordering::Equal,
            (None, Some(_)) => return std::cmp::Ordering::Less,
            (Some(_), None) => return std::cmp::Ordering::Greater,
            (Some(x), Some(y)) if x.is_ascii_digit() && y.is_ascii_digit() => {
                let mut na = String::new();
                while let Some(c) = ai.peek().copied().filter(char::is_ascii_digit) {
                    na.push(c);
                    ai.next();
                }
                let mut nb = String::new();
                while let Some(c) = bi.peek().copied().filter(char::is_ascii_digit) {
                    nb.push(c);
                    bi.next();
                }
                let (va, vb) = (na.trim_start_matches('0'), nb.trim_start_matches('0'));
                let ord = va.len().cmp(&vb.len()).then_with(|| va.cmp(vb));
                if ord != std::cmp::Ordering::Equal {
                    return ord;
                }
            }
            (Some(x), Some(y)) => {
                let ord = x.to_lowercase().cmp(y.to_lowercase());
                if ord != std::cmp::Ordering::Equal {
                    return ord;
                }
                ai.next();
                bi.next();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn listing_lines_parse_in_both_formats() {
        let posix = parse_listing_line(
            "-rw-r--r--    1 ftp      ftp      1048576 Jan 02  2024 Movie (2024).mkv",
            false,
        )
        .unwrap();
        assert_eq!(posix.name(), "Movie (2024).mkv");
        assert_eq!(posix.size(), 1_048_576);
        let dos =
            parse_listing_line("01-02-24  10:30AM       <DIR>          Season 1", false).unwrap();
        assert!(dos.is_directory());
        let mlsd = parse_listing_line(
            "type=file;size=42;modify=20240102103000; name with spaces; and semicolons.mp4",
            true,
        )
        .unwrap();
        assert_eq!(mlsd.name(), "name with spaces; and semicolons.mp4");
        assert!(parse_listing_line("total 12", false).is_none());
    }

    #[test]
    fn natural_ordering_of_episode_names() {
        let mut names = vec!["Episode 10.mkv", "Episode 2.mkv", "episode 1.mkv"];
        names.sort_by(|a, b| natural_cmp(a, b));
        assert_eq!(
            names,
            vec!["episode 1.mkv", "Episode 2.mkv", "Episode 10.mkv"]
        );
    }

    #[test]
    fn latin1_round_trips_and_rejects_wide_chars() {
        use suppaftp::Encoding;
        let bytes = Latin1.encode("Café").unwrap();
        assert_eq!(bytes, b"Caf\xe9");
        assert_eq!(Latin1.decode(&bytes), "Café");
        assert!(Latin1.encode("映画").is_err());
    }

    #[test]
    fn paths_join_without_double_slashes() {
        assert_eq!(join_path("/", "Movies"), "/Movies");
        assert_eq!(join_path("/Movies", "A.mkv"), "/Movies/A.mkv");
        assert_eq!(join_path("/Movies/", "A.mkv"), "/Movies/A.mkv");
    }
}
