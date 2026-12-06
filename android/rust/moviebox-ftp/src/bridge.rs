//! FTP → HTTP loopback bridge so standard players (Media3 ExoPlayer) can stream and seek
//! FTP files without downloading them first.
//!
//! - Serves exactly one remote file on `127.0.0.1:<port>/<token>/<name>`. The 128-bit random
//!   token keeps other apps on the device from using the bridge (loopback ports are visible
//!   to every app).
//! - A `Range: bytes=N-[M]` request becomes `REST N` + `RETR`; data is copied in 64 KB
//!   chunks, so memory use stays bounded no matter how large the file is.
//! - At most two FTP sessions are used at once (servers commonly limit connections per
//!   user); an idle session is reused when a transfer finished cleanly.
//! - When the player disconnects or stops reading, the FTP transfer is dropped.
//! - If the server lacks `REST STREAM` (or `SIZE`), the bridge serves the file from the
//!   start only and reports `seekable = false`, so the app can explain that seeking is
//!   unavailable and offer a download instead.
use std::sync::Arc;
use std::time::Duration;

use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{Mutex, Semaphore, watch};

use crate::classify::mime_type;
use crate::config::FtpConfig;
use crate::error::FtpSourceError;
use crate::session::FtpSession;

const MAX_LINE: usize = 8 * 1024;
const MAX_HEADERS: usize = 64;
const CHUNK: usize = 64 * 1024;
const MAX_FTP_SESSIONS: usize = 2;

struct BridgeState {
    config: FtpConfig,
    path: String,
    size: Option<u64>,
    seekable: bool,
    token: String,
    idle: Mutex<Option<FtpSession>>,
    permits: Semaphore,
}

pub struct FtpBridge {
    port: u16,
    token: String,
    file_name: String,
    size: Option<u64>,
    seekable: bool,
    shutdown: watch::Sender<bool>,
}

impl FtpBridge {
    /// Connects once to check the file (size, resume support), then starts serving.
    /// Must be called inside a tokio runtime.
    pub async fn start(config: FtpConfig, path: String) -> Result<FtpBridge, FtpSourceError> {
        if path.is_empty() || path.contains(['\r', '\n', '\0']) {
            return Err(FtpSourceError::InvalidConfig(
                "invalid file path".to_string(),
            ));
        }
        let mut session = FtpSession::connect(&config).await?;
        let size = session.size(&path).await?;
        let seekable = session.capabilities.rest && size.is_some();
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let port = listener.local_addr()?.port();
        let token = random_token();
        let file_name = path.rsplit('/').next().unwrap_or("media").to_string();
        let state = Arc::new(BridgeState {
            config,
            path,
            size,
            seekable,
            token: token.clone(),
            idle: Mutex::new(Some(session)),
            permits: Semaphore::new(MAX_FTP_SESSIONS),
        });
        let (shutdown, shutdown_rx) = watch::channel(false);
        tokio::spawn(serve(listener, state, shutdown_rx));
        Ok(FtpBridge {
            port,
            token,
            file_name,
            size,
            seekable,
            shutdown,
        })
    }

    /// Loopback URL for the player. The file name is kept so players can infer the format.
    pub fn url(&self) -> String {
        let name: String = self
            .file_name
            .bytes()
            .map(|b| {
                if b.is_ascii_alphanumeric() || b"-._".contains(&b) {
                    (b as char).to_string()
                } else {
                    format!("%{b:02X}")
                }
            })
            .collect();
        format!("http://127.0.0.1:{}/{}/{}", self.port, self.token, name)
    }

    pub fn size(&self) -> Option<u64> {
        self.size
    }

    pub fn seekable(&self) -> bool {
        self.seekable
    }

    pub fn port(&self) -> u16 {
        self.port
    }

    pub fn shutdown(&self) {
        let _ = self.shutdown.send(true);
    }
}

impl Drop for FtpBridge {
    fn drop(&mut self) {
        self.shutdown();
    }
}

fn random_token() -> String {
    let mut bytes = [0u8; 16];
    rand::fill(&mut bytes);
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

async fn serve(
    listener: TcpListener,
    state: Arc<BridgeState>,
    mut shutdown: watch::Receiver<bool>,
) {
    loop {
        let accepted = tokio::select! {
            accepted = listener.accept() => accepted,
            _ = shutdown.changed() => break,
        };
        let Ok((stream, _)) = accepted else {
            tokio::time::sleep(Duration::from_millis(50)).await;
            continue;
        };
        let _ = stream.set_nodelay(true);
        let state = Arc::clone(&state);
        let mut conn_shutdown = shutdown.clone();
        tokio::spawn(async move {
            tokio::select! {
                _ = handle_connection(stream, &state) => {}
                _ = conn_shutdown.changed() => {}
            }
        });
    }
    if let Some(session) = state.idle.lock().await.take() {
        session.quit().await;
    }
}

struct HttpRequest {
    method: String,
    path: String,
    range: Option<(u64, Option<u64>)>,
    close: bool,
}

async fn read_request(
    reader: &mut BufReader<tokio::net::tcp::OwnedReadHalf>,
) -> Option<HttpRequest> {
    let mut line = String::new();
    let n = tokio::time::timeout(Duration::from_secs(120), reader.read_line(&mut line))
        .await
        .ok()?
        .ok()?;
    if n == 0 || line.len() > MAX_LINE {
        return None;
    }
    let mut parts = line.split_whitespace();
    let method = parts.next()?.to_string();
    let path = parts.next()?.to_string();
    let mut range = None;
    let mut close = false;
    for _ in 0..MAX_HEADERS {
        let mut header = String::new();
        if reader.read_line(&mut header).await.ok()? == 0 || header.len() > MAX_LINE {
            return None;
        }
        let header = header.trim();
        if header.is_empty() {
            return Some(HttpRequest {
                method,
                path,
                range,
                close,
            });
        }
        if let Some((name, value)) = header.split_once(':') {
            let name = name.trim();
            if name.eq_ignore_ascii_case("range") {
                range = parse_range(value.trim());
            } else if name.eq_ignore_ascii_case("connection")
                && value.trim().eq_ignore_ascii_case("close")
            {
                close = true;
            }
        }
    }
    None
}

/// Single `bytes=start-[end]` ranges (what media players send).
pub(crate) fn parse_range(value: &str) -> Option<(u64, Option<u64>)> {
    let spec = value.strip_prefix("bytes=")?;
    if spec.contains(',') {
        return None;
    }
    let (start, end) = spec.split_once('-')?;
    let start = start.trim().parse().ok()?;
    let end = match end.trim() {
        "" => None,
        e => Some(e.parse().ok()?),
    };
    if end.is_some_and(|e| e < start) {
        return None;
    }
    Some((start, end))
}

async fn write_simple(
    writer: &mut tokio::net::tcp::OwnedWriteHalf,
    status: &str,
) -> std::io::Result<()> {
    writer
        .write_all(
            format!("HTTP/1.1 {status}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
                .as_bytes(),
        )
        .await
}

async fn handle_connection(stream: TcpStream, state: &BridgeState) {
    let (reader, mut writer) = stream.into_split();
    let mut reader = BufReader::new(reader);
    while let Some(request) = read_request(&mut reader).await {
        let expected_prefix = format!("/{}/", state.token);
        if !request.path.starts_with(&expected_prefix) {
            let _ = write_simple(&mut writer, "404 Not Found").await;
            return;
        }
        let head_only = match request.method.as_str() {
            "GET" => false,
            "HEAD" => true,
            _ => {
                let _ = write_simple(&mut writer, "405 Method Not Allowed").await;
                return;
            }
        };
        let keep_open = respond(&mut writer, state, &request, head_only).await;
        if !keep_open || request.close {
            return;
        }
    }
}

/// Writes one response. Returns whether the HTTP connection can serve another request.
async fn respond(
    writer: &mut tokio::net::tcp::OwnedWriteHalf,
    state: &BridgeState,
    request: &HttpRequest,
    head_only: bool,
) -> bool {
    let mime = mime_type(&state.path);
    let (start, end) = match (request.range, state.size) {
        (Some((start, end)), Some(size)) => {
            if start >= size {
                let _ = writer
                    .write_all(format!("HTTP/1.1 416 Range Not Satisfiable\r\nContent-Range: bytes */{size}\r\nContent-Length: 0\r\n\r\n").as_bytes())
                    .await;
                return true;
            }
            (start, Some(end.unwrap_or(size - 1).min(size - 1)))
        }
        (Some((start, end)), None) => (start, end),
        (None, size) => (0, size.map(|s| s.saturating_sub(1))),
    };
    if start > 0 && !state.seekable {
        let _ = write_simple(writer, "416 Range Not Satisfiable").await;
        return false;
    }
    let partial = request.range.is_some() && state.seekable;
    let length = end.map(|e| e - start + 1);
    let mut head = if partial {
        format!(
            "HTTP/1.1 206 Partial Content\r\nContent-Range: bytes {start}-{}/{}\r\n",
            end.unwrap_or(0),
            state
                .size
                .map(|s| s.to_string())
                .unwrap_or_else(|| "*".to_string())
        )
    } else {
        "HTTP/1.1 200 OK\r\n".to_string()
    };
    head.push_str(&format!("Content-Type: {mime}\r\n"));
    if let Some(length) = length {
        head.push_str(&format!("Content-Length: {length}\r\n"));
    }
    if state.seekable {
        head.push_str("Accept-Ranges: bytes\r\n");
    } else {
        head.push_str("Accept-Ranges: none\r\n");
    }
    let keep_alive = length.is_some();
    head.push_str(if keep_alive {
        "Connection: keep-alive\r\n\r\n"
    } else {
        "Connection: close\r\n\r\n"
    });

    if head_only {
        return writer.write_all(head.as_bytes()).await.is_ok() && keep_alive;
    }

    let Ok(_permit) = state.permits.acquire().await else {
        return false;
    };
    let mut session = match state.idle.lock().await.take() {
        Some(session) => session,
        None => match FtpSession::connect(&state.config).await {
            Ok(session) => session,
            Err(error) => {
                log::warn!("ftp bridge: connection failed ({error})");
                let _ = write_simple(writer, "502 Bad Gateway").await;
                return false;
            }
        },
    };
    let mut transfer = match session.open_read(&state.path, start).await {
        Ok(transfer) => transfer,
        Err(error) => {
            log::warn!("ftp bridge: transfer failed ({error})");
            let status = match error {
                FtpSourceError::NotFound(_) => "404 Not Found",
                FtpSourceError::PermissionDenied => "403 Forbidden",
                FtpSourceError::ResumeUnsupported => "416 Range Not Satisfiable",
                _ => "502 Bad Gateway",
            };
            let _ = write_simple(writer, status).await;
            return false;
        }
    };
    if writer.write_all(head.as_bytes()).await.is_err() {
        return false;
    }

    let mut remaining = length;
    let mut buf = vec![0u8; CHUNK];
    let mut reached_eof = false;
    loop {
        let want = remaining.map_or(CHUNK as u64, |r| r.min(CHUNK as u64)) as usize;
        if want == 0 {
            break;
        }
        let read =
            match tokio::time::timeout(Duration::from_secs(60), transfer.read(&mut buf[..want]))
                .await
            {
                Ok(Ok(0)) => {
                    reached_eof = true;
                    break;
                }
                Ok(Ok(n)) => n,
                _ => return false,
            };
        if writer.write_all(&buf[..read]).await.is_err() {
            // The player went away (seek or stop): drop the FTP transfer and session.
            return false;
        }
        if let Some(r) = remaining.as_mut() {
            *r -= read as u64;
        }
    }
    let _ = writer.flush().await;
    let sent_all = remaining.is_none_or(|r| r == 0);
    // Reuse the FTP session only when its transfer ran to the end of the file; a transfer
    // stopped part-way is abandoned together with its control connection.
    let ftp_at_eof = reached_eof || {
        let mut probe = [0u8; 1];
        end.is_some_and(|e| Some(e + 1) == state.size)
            && matches!(
                tokio::time::timeout(Duration::from_secs(5), transfer.read(&mut probe)).await,
                Ok(Ok(0))
            )
    };
    if ftp_at_eof && session.finish_read(transfer).await.is_ok() {
        *state.idle.lock().await = Some(session);
    }
    keep_alive && sent_all
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ranges_parse_like_players_send_them() {
        assert_eq!(parse_range("bytes=0-"), Some((0, None)));
        assert_eq!(parse_range("bytes=100-199"), Some((100, Some(199))));
        assert_eq!(parse_range("bytes=5-1"), None);
        assert_eq!(parse_range("bytes=0-1,5-9"), None);
        assert_eq!(parse_range("items=0-1"), None);
    }

    #[test]
    fn tokens_are_long_and_unique() {
        let (a, b) = (random_token(), random_token());
        assert_eq!(a.len(), 32);
        assert_ne!(a, b);
    }
}
