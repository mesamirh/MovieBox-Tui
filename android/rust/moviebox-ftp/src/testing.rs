//! A small in-process FTP server for automated tests (no external server needed in CI).
//!
//! Serves an in-memory file tree on `127.0.0.1` and can be configured to require a login,
//! to lack `REST`, `EPSV` or `MLSD`, to drop a transfer part-way, and to refuse sessions
//! beyond a limit. Its `PASV` reply deliberately advertises a bogus TEST-NET address
//! (192.0.2.1): clients must use the control connection's peer instead.
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::{TcpListener, TcpStream};

#[derive(Debug, Clone)]
pub struct MockOptions {
    /// `None` accepts anonymous logins only; `Some((user, password))` requires those.
    pub credentials: Option<(String, String)>,
    pub rest: bool,
    pub epsv: bool,
    pub mlsd: bool,
    /// Close the data connection after this many bytes on the first `RETR`.
    pub drop_first_transfer_after: Option<usize>,
    pub max_sessions: Option<usize>,
}

impl Default for MockOptions {
    fn default() -> Self {
        MockOptions {
            credentials: None,
            rest: true,
            epsv: true,
            mlsd: true,
            drop_first_transfer_after: None,
            max_sessions: None,
        }
    }
}

pub struct MockFtpServer {
    pub port: u16,
    commands: Arc<Mutex<Vec<String>>>,
    task: tokio::task::JoinHandle<()>,
}

impl MockFtpServer {
    pub async fn start(files: Vec<(&str, Vec<u8>)>, options: MockOptions) -> MockFtpServer {
        let listener = TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind mock ftp");
        let port = listener.local_addr().expect("addr").port();
        let files: Arc<BTreeMap<String, Vec<u8>>> =
            Arc::new(files.into_iter().map(|(p, d)| (p.to_string(), d)).collect());
        let commands = Arc::new(Mutex::new(Vec::new()));
        let sessions = Arc::new(AtomicUsize::new(0));
        let drops = Arc::new(AtomicUsize::new(0));
        let log = Arc::clone(&commands);
        let task = tokio::spawn(async move {
            while let Ok((socket, _)) = listener.accept().await {
                let (files, options, log, sessions, drops) = (
                    Arc::clone(&files),
                    options.clone(),
                    Arc::clone(&log),
                    Arc::clone(&sessions),
                    Arc::clone(&drops),
                );
                tokio::spawn(async move {
                    let active = sessions.fetch_add(1, Ordering::SeqCst) + 1;
                    let _ = session(socket, &files, &options, &log, active, &drops).await;
                    sessions.fetch_sub(1, Ordering::SeqCst);
                });
            }
        });
        MockFtpServer {
            port,
            commands,
            task,
        }
    }

    /// Commands received so far (passwords masked).
    pub fn commands(&self) -> Vec<String> {
        self.commands.lock().map(|c| c.clone()).unwrap_or_default()
    }
}

impl Drop for MockFtpServer {
    fn drop(&mut self) {
        self.task.abort();
    }
}

fn is_dir(files: &BTreeMap<String, Vec<u8>>, path: &str) -> bool {
    let prefix = if path == "/" {
        "/".to_string()
    } else {
        format!("{}/", path.trim_end_matches('/'))
    };
    files.keys().any(|k| k.starts_with(&prefix))
}

fn children(files: &BTreeMap<String, Vec<u8>>, dir: &str) -> Vec<(String, Option<usize>)> {
    let prefix = if dir == "/" {
        "/".to_string()
    } else {
        format!("{}/", dir.trim_end_matches('/'))
    };
    let mut out: BTreeMap<String, Option<usize>> = BTreeMap::new();
    for (path, data) in files {
        if let Some(rest) = path.strip_prefix(&prefix) {
            match rest.split_once('/') {
                Some((child_dir, _)) => {
                    out.entry(child_dir.to_string()).or_insert(None);
                }
                None => {
                    out.insert(rest.to_string(), Some(data.len()));
                }
            }
        }
    }
    out.into_iter().collect()
}

fn resolve(cwd: &str, arg: &str) -> String {
    let joined = if arg.starts_with('/') {
        arg.to_string()
    } else {
        format!("{}/{}", cwd.trim_end_matches('/'), arg)
    };
    let mut parts: Vec<&str> = Vec::new();
    for part in joined.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            p => parts.push(p),
        }
    }
    format!("/{}", parts.join("/"))
}

async fn reply(socket: &mut tokio::net::tcp::OwnedWriteHalf, text: &str) -> std::io::Result<()> {
    socket.write_all(text.as_bytes()).await?;
    socket.write_all(b"\r\n").await
}

async fn accept_data(listener: Option<TcpListener>) -> Option<TcpStream> {
    let listener = listener?;
    tokio::time::timeout(Duration::from_secs(5), listener.accept())
        .await
        .ok()?
        .ok()
        .map(|(s, _)| s)
}

async fn session(
    socket: TcpStream,
    files: &BTreeMap<String, Vec<u8>>,
    options: &MockOptions,
    log: &Mutex<Vec<String>>,
    active_sessions: usize,
    drops: &AtomicUsize,
) -> std::io::Result<()> {
    let (reader, mut writer) = socket.into_split();
    let mut reader = BufReader::new(reader);
    if options
        .max_sessions
        .is_some_and(|max| active_sessions > max)
    {
        return reply(&mut writer, "421 Too many connections").await;
    }
    reply(&mut writer, "220 Mock FTP ready").await?;
    let (mut user, mut logged_in, mut cwd, mut rest) =
        (String::new(), false, "/".to_string(), 0usize);
    let mut data: Option<TcpListener> = None;
    let mut line = String::new();
    loop {
        line.clear();
        if reader.read_line(&mut line).await? == 0 {
            return Ok(());
        }
        let text = line.trim_end();
        let (cmd, arg) = match text.split_once(' ') {
            Some((c, a)) => (c.to_ascii_uppercase(), a.to_string()),
            None => (text.to_ascii_uppercase(), String::new()),
        };
        if let Ok(mut l) = log.lock() {
            l.push(if cmd == "PASS" {
                "PASS ****".to_string()
            } else {
                text.to_string()
            });
        }
        let open = matches!(
            cmd.as_str(),
            "USER" | "PASS" | "FEAT" | "SYST" | "QUIT" | "OPTS" | "AUTH"
        );
        if !logged_in && !open {
            reply(&mut writer, "530 Please login").await?;
            continue;
        }
        match cmd.as_str() {
            "USER" => {
                user = arg;
                reply(&mut writer, "331 Password required").await?;
            }
            "PASS" => {
                let ok = match &options.credentials {
                    None => user == "anonymous",
                    Some((u, p)) => &user == u && &arg == p,
                };
                logged_in = ok;
                reply(
                    &mut writer,
                    if ok {
                        "230 Logged in"
                    } else {
                        "530 Login incorrect"
                    },
                )
                .await?;
            }
            "AUTH" => reply(&mut writer, "502 TLS not available").await?,
            "FEAT" => {
                let mut feat =
                    String::from("211-Features:\r\n SIZE\r\n UTF8\r\n EPSV\r\n PASV\r\n");
                if options.rest {
                    feat.push_str(" REST STREAM\r\n");
                }
                if options.mlsd {
                    feat.push_str(" MLST type*;size*;modify*;\r\n");
                }
                feat.push_str("211 End");
                reply(&mut writer, &feat).await?;
            }
            "SYST" => reply(&mut writer, "215 UNIX Type: L8").await?,
            "OPTS" | "TYPE" | "NOOP" | "MODE" | "STRU" => reply(&mut writer, "200 OK").await?,
            "PWD" => {
                reply(
                    &mut writer,
                    &format!("257 \"{cwd}\" is the current directory"),
                )
                .await?
            }
            "CWD" => {
                let target = resolve(&cwd, &arg);
                if is_dir(files, &target) {
                    cwd = target;
                    reply(&mut writer, "250 OK").await?;
                } else {
                    reply(&mut writer, "550 No such directory").await?;
                }
            }
            "EPSV" if options.epsv => {
                let listener = TcpListener::bind("127.0.0.1:0").await?;
                let port = listener.local_addr()?.port();
                data = Some(listener);
                reply(
                    &mut writer,
                    &format!("229 Entering Extended Passive Mode (|||{port}|)"),
                )
                .await?;
            }
            "EPSV" => reply(&mut writer, "502 EPSV not implemented").await?,
            "PASV" => {
                let listener = TcpListener::bind("127.0.0.1:0").await?;
                let port = listener.local_addr()?.port();
                data = Some(listener);
                // Deliberately wrong address: a compliant client ignores it.
                reply(
                    &mut writer,
                    &format!(
                        "227 Entering Passive Mode (192,0,2,1,{},{})",
                        port / 256,
                        port % 256
                    ),
                )
                .await?;
            }
            "REST" if options.rest => {
                rest = arg.parse().unwrap_or(0);
                reply(&mut writer, &format!("350 Restarting at {rest}")).await?;
            }
            "REST" => reply(&mut writer, "502 REST not implemented").await?,
            "SIZE" => match files.get(&resolve(&cwd, &arg)) {
                Some(content) => reply(&mut writer, &format!("213 {}", content.len())).await?,
                None => reply(&mut writer, "550 No such file").await?,
            },
            "RETR" => {
                let Some(content) = files.get(&resolve(&cwd, &arg)) else {
                    reply(&mut writer, "550 No such file").await?;
                    continue;
                };
                reply(&mut writer, "150 Opening BINARY mode data connection").await?;
                let Some(mut conn) = accept_data(data.take()).await else {
                    reply(&mut writer, "425 Cannot open data connection").await?;
                    continue;
                };
                let start = rest.min(content.len());
                rest = 0;
                let mut body = &content[start..];
                let mut dropped = false;
                if let Some(limit) = options.drop_first_transfer_after
                    && drops.fetch_add(1, Ordering::SeqCst) == 0
                    && body.len() > limit
                {
                    body = &body[..limit];
                    dropped = true;
                }
                let _ = conn.write_all(body).await;
                let _ = conn.shutdown().await;
                drop(conn);
                if dropped {
                    reply(&mut writer, "426 Connection closed; transfer aborted").await?;
                } else {
                    reply(&mut writer, "226 Transfer complete").await?;
                }
            }
            "MLSD" | "LIST" => {
                if cmd == "MLSD" && !options.mlsd {
                    reply(&mut writer, "502 MLSD not implemented").await?;
                    continue;
                }
                let dir = if arg.is_empty() || arg.starts_with('-') {
                    cwd.clone()
                } else {
                    resolve(&cwd, &arg)
                };
                if !is_dir(files, &dir) {
                    reply(&mut writer, "550 No such directory").await?;
                    continue;
                }
                reply(&mut writer, "150 Here comes the listing").await?;
                let Some(mut conn) = accept_data(data.take()).await else {
                    reply(&mut writer, "425 Cannot open data connection").await?;
                    continue;
                };
                let mut listing = String::new();
                for (name, size) in children(files, &dir) {
                    match (cmd.as_str(), size) {
                        ("MLSD", Some(size)) => listing.push_str(&format!(
                            "type=file;size={size};modify=20240102103000; {name}\r\n"
                        )),
                        ("MLSD", None) => {
                            listing.push_str(&format!("type=dir;modify=20240102103000; {name}\r\n"))
                        }
                        (_, Some(size)) => listing.push_str(&format!(
                            "-rw-r--r--    1 ftp      ftp      {size:>10} Jan 02  2024 {name}\r\n"
                        )),
                        (_, None) => listing.push_str(&format!(
                            "drwxr-xr-x    2 ftp      ftp            4096 Jan 02  2024 {name}\r\n"
                        )),
                    }
                }
                let _ = conn.write_all(listing.as_bytes()).await;
                let _ = conn.shutdown().await;
                drop(conn);
                reply(&mut writer, "226 Directory send OK").await?;
            }
            "ABOR" => reply(&mut writer, "226 Abort OK").await?,
            "QUIT" => {
                reply(&mut writer, "221 Goodbye").await?;
                return Ok(());
            }
            _ => reply(&mut writer, "502 Command not implemented").await?,
        }
    }
}
