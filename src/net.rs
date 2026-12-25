use std::net::SocketAddr;
use std::sync::Arc;

use hickory_resolver::TokioResolver;
use hickory_resolver::config::{LookupIpStrategy, NameServerConfig, ResolverConfig};
use reqwest::dns::{Addrs, Name, Resolve, Resolving};

pub const DEFAULT_BROWSER_USER_AGENT: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/120.0.0.0 Safari/537.36";
pub const APP_HTTP_USER_AGENT: &str = concat!("MovieBox-Tui/", env!("CARGO_PKG_VERSION"));

static GLOBAL_RESOLVER: std::sync::LazyLock<Arc<TokioResolver>> =
    std::sync::LazyLock::new(|| Arc::new(build_resolver()));

static FALLBACK_RESOLVER: std::sync::LazyLock<Arc<TokioResolver>> =
    std::sync::LazyLock::new(|| Arc::new(build_fallback_resolver()));

fn build_fallback_resolver() -> TokioResolver {
    let mut builder = TokioResolver::builder_with_config(fallback_config(), Default::default());
    builder.options_mut().ip_strategy = LookupIpStrategy::Ipv4AndIpv6;
    builder.build().expect("fallback resolver build")
}

#[derive(Debug, Default, Clone)]
pub struct FallbackResolver;

impl FallbackResolver {
    pub fn new() -> Self {
        Self
    }
}

fn fallback_config() -> ResolverConfig {
    let servers: Vec<NameServerConfig> = [
        "1.1.1.1",
        "1.0.0.1",
        "8.8.8.8",
        "8.8.4.4",
        "9.9.9.9",
        "149.112.112.112",
    ]
    .into_iter()
    .filter_map(|s| s.parse::<std::net::IpAddr>().ok())
    .map(NameServerConfig::udp_and_tcp)
    .collect();
    ResolverConfig::from_name_servers(servers)
}

#[cfg(not(target_os = "android"))]
fn build_resolver() -> TokioResolver {
    let mut builder = match TokioResolver::builder_tokio() {
        Ok(builder) => builder,
        Err(e) => {
            log::warn!(
                "system DNS resolver failed ({e}); falling back to public DNS (Cloudflare/Google/Quad9)"
            );
            TokioResolver::builder_with_config(fallback_config(), Default::default())
        }
    };
    builder.options_mut().ip_strategy = LookupIpStrategy::Ipv4AndIpv6;
    builder.build().expect("resolver build")
}

#[cfg(target_os = "android")]
fn build_resolver() -> TokioResolver {
    log::warn!(
        "android system DNS needs an initialized ndk-context, which termux does not provide; using public DNS (Cloudflare/Google/Quad9)"
    );
    let mut builder = TokioResolver::builder_with_config(fallback_config(), Default::default());
    builder.options_mut().ip_strategy = LookupIpStrategy::Ipv4AndIpv6;
    builder.build().expect("resolver build")
}

fn is_non_public_ip(ip: std::net::IpAddr) -> bool {
    match ip {
        std::net::IpAddr::V4(v4) => {
            v4.is_private()
                || v4.is_loopback()
                || v4.is_link_local()
                || v4.is_unspecified()
                || v4.is_broadcast()
                || v4.is_documentation()
                || v4.is_multicast()
        }
        std::net::IpAddr::V6(v6) => {
            v6.is_loopback()
                || v6.is_unique_local()
                || v6.is_unicast_link_local()
                || v6.is_unspecified()
                || v6.is_multicast()
                || v6
                    .to_ipv4_mapped()
                    .is_some_and(|v4| is_non_public_ip(std::net::IpAddr::V4(v4)))
        }
    }
}

fn name_allows_non_public(name: &str) -> bool {
    let name = name.trim_end_matches('.');
    if let Ok(ip) = name.parse::<std::net::IpAddr>() {
        return match ip {
            std::net::IpAddr::V4(v4) => v4.is_loopback() || v4.is_private(),
            std::net::IpAddr::V6(v6) => {
                v6.is_loopback()
                    || v6.is_unique_local()
                    || v6
                        .to_ipv4_mapped()
                        .is_some_and(|v4| v4.is_loopback() || v4.is_private())
            }
        };
    }
    let lower = name.trim_end_matches('.').to_ascii_lowercase();
    lower == "localhost"
        || lower.ends_with(".localhost")
        || lower.ends_with(".local")
        || lower.ends_with(".internal")
        || lower.ends_with(".lan")
        || lower.ends_with(".home")
}

fn filter_public_addrs(name: &str, addrs: Vec<SocketAddr>) -> Vec<SocketAddr> {
    if name_allows_non_public(name) {
        return addrs;
    }
    addrs
        .into_iter()
        .filter(|a| !is_non_public_ip(a.ip()))
        .collect()
}

impl Resolve for FallbackResolver {
    fn resolve(&self, name: Name) -> Resolving {
        let primary = Arc::clone(&GLOBAL_RESOLVER);
        let fallback = Arc::clone(&FALLBACK_RESOLVER);
        Box::pin(async move {
            let host = name.as_str().to_string();
            let lookup_to_addrs = |lookup: hickory_resolver::lookup_ip::LookupIp| {
                let addrs: Vec<SocketAddr> = lookup
                    .into_iter()
                    .map(|address| SocketAddr::new(address, 0))
                    .collect();
                filter_public_addrs(&host, addrs)
            };
            match primary.lookup_ip(&host).await {
                Ok(lookup) => {
                    let filtered = lookup_to_addrs(lookup);
                    if !filtered.is_empty() {
                        let addrs: Addrs = Box::new(filtered.into_iter());
                        return Ok(addrs);
                    }
                    log::warn!(
                        "primary DNS for {host} resolved only to non-public addresses; trying fallback DNS"
                    );
                }
                Err(primary_err) => {
                    log::debug!(
                        "primary DNS lookup for {host} failed ({primary_err}); retrying with fallback public DNS"
                    );
                }
            }
            let lookup = fallback.lookup_ip(&host).await.map_err(
                |fallback_err| -> Box<dyn std::error::Error + Send + Sync> {
                    log::warn!("fallback DNS lookup for {host} also failed: {fallback_err}");
                    Box::new(std::io::Error::new(
                        std::io::ErrorKind::NotFound,
                        format!("DNS lookup failed for {host}"),
                    ))
                },
            )?;
            let filtered = lookup_to_addrs(lookup);
            if filtered.is_empty() {
                return Err(Box::new(std::io::Error::new(
                    std::io::ErrorKind::PermissionDenied,
                    format!("{host} resolved only to non-public addresses"),
                ))
                    as Box<dyn std::error::Error + Send + Sync>);
            }
            let addrs: Addrs = Box::new(filtered.into_iter());
            Ok(addrs)
        })
    }
}

pub fn http_client_builder_base() -> reqwest::ClientBuilder {
    reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::custom(|attempt| {
            if attempt.previous().len() >= 10 {
                attempt.error("too many redirects")
            } else if !crate::proxy::is_safe_proxy_url(attempt.url().as_str())
                || (attempt.url().scheme() == "http"
                    && attempt
                        .previous()
                        .last()
                        .is_some_and(|u| u.scheme() == "https"))
            {
                attempt.stop()
            } else {
                attempt.follow()
            }
        }))
        .dns_resolver(Arc::new(FallbackResolver::new()))
        .tcp_nodelay(true)
        .tcp_keepalive(Some(std::time::Duration::from_secs(45)))
        .pool_idle_timeout(Some(std::time::Duration::from_secs(90)))
        .pool_max_idle_per_host(8)
        .connect_timeout(std::time::Duration::from_secs(15))
}

pub fn http_client_builder() -> reqwest::ClientBuilder {
    http_client_builder_base().timeout(std::time::Duration::from_secs(60))
}

pub fn build_http_client<F>(make: F) -> reqwest::Client
where
    F: Fn() -> reqwest::ClientBuilder,
{
    match make().build() {
        Ok(client) => client,
        Err(e) => {
            log::error!("http client build failed ({e}); retrying without proxy env");
            make()
                .no_proxy()
                .build()
                .expect("http client build failed even without proxy")
        }
    }
}

pub async fn read_capped(resp: reqwest::Response, max_bytes: usize) -> Result<Vec<u8>, String> {
    use futures::StreamExt;
    let mut out = Vec::new();
    let mut stream = resp.bytes_stream();
    while let Some(chunk) = stream.next().await {
        let chunk = chunk.map_err(|e| e.to_string())?;
        if out.len().saturating_add(chunk.len()) > max_bytes {
            return Err(format!("response exceeds {max_bytes} byte cap"));
        }
        out.extend_from_slice(&chunk);
    }
    Ok(out)
}

pub async fn read_capped_text(resp: reqwest::Response, max_bytes: usize) -> Result<String, String> {
    let bytes = read_capped(resp, max_bytes).await?;
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

pub async fn probe_url(url: &str, timeout: std::time::Duration) -> bool {
    static PROBE_CLIENT: std::sync::LazyLock<reqwest::Client> =
        std::sync::LazyLock::new(|| build_http_client(http_client_builder_base));
    match tokio::time::timeout(timeout, PROBE_CLIENT.head(url).send()).await {
        Ok(Ok(resp)) if resp.status().is_success() || resp.status().is_redirection() => {
            return true;
        }
        Ok(Ok(resp)) => {
            log::debug!(
                "probe HEAD non-success for {}: {}",
                crate::logging::sanitize_url(url),
                resp.status()
            );
        }
        Ok(Err(e)) => {
            log::debug!(
                "probe HEAD error for {}: {e}",
                crate::logging::sanitize_url(url)
            );
        }
        Err(_) => {
            log::debug!(
                "probe HEAD timed out for {}",
                crate::logging::sanitize_url(url)
            );
        }
    }
    match tokio::time::timeout(
        timeout,
        PROBE_CLIENT
            .get(url)
            .header(reqwest::header::RANGE, "bytes=0-0")
            .send(),
    )
    .await
    {
        Ok(Ok(resp)) => resp.status().is_success() || resp.status().is_redirection(),
        Ok(Err(e)) => {
            log::debug!(
                "probe GET error for {}: {e}",
                crate::logging::sanitize_url(url)
            );
            false
        }
        Err(_) => false,
    }
}

pub fn is_http_url(source: &str) -> bool {
    let trimmed = source.trim();
    trimmed
        .get(..7)
        .is_some_and(|p| p.eq_ignore_ascii_case("http://"))
        || trimmed
            .get(..8)
            .is_some_and(|p| p.eq_ignore_ascii_case("https://"))
}

pub fn encode_path_segment(segment: &str) -> String {
    let mut out = String::with_capacity(segment.len());
    for c in segment.chars() {
        if matches!(c, '/' | '?' | '#' | '\\' | '%' | ' ') || c.is_control() {
            for byte in c.encode_utf8(&mut [0u8; 4]).bytes() {
                out.push_str(&format!("%{byte:02X}"));
            }
        } else {
            out.push(c);
        }
    }
    out
}

pub fn open_external_url(url: &str) -> std::io::Result<()> {
    if crate::config::is_test_environment() {
        return Ok(());
    }
    open::that(url)
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fallback_config_contains_public_resolvers() {
        let config = fallback_config();
        let servers = config.name_servers();
        assert_eq!(servers.len(), 6);
        for expected in ["1.1.1.1", "8.8.8.8", "9.9.9.9"] {
            let ip: std::net::IpAddr = expected.parse().unwrap();
            assert!(
                servers.iter().any(|server| server.ip == ip),
                "missing fallback resolver {expected}"
            );
        }
    }

    #[tokio::test]
    async fn built_resolver_prefers_ipv4_and_ipv6_lookup() {
        let resolver = build_resolver();
        assert_eq!(
            resolver.options().ip_strategy,
            LookupIpStrategy::Ipv4AndIpv6
        );
    }

    #[tokio::test]
    async fn probe_url_falls_back_from_head_to_ranged_get() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            for _ in 0..2 {
                if let Ok((mut stream, _)) = listener.accept().await {
                    let mut buf = [0u8; 1024];
                    let n = stream.read(&mut buf).await.unwrap_or(0);
                    let req = String::from_utf8_lossy(&buf[..n]);
                    if req.starts_with("HEAD ") {
                        let _ = stream
                            .write_all(
                                b"HTTP/1.1 405 Method Not Allowed\r\nContent-Length: 0\r\n\r\n",
                            )
                            .await;
                    } else if req.starts_with("GET ")
                        && req.to_ascii_lowercase().contains("range: bytes=0-0")
                    {
                        let _ = stream
                            .write_all(
                                b"HTTP/1.1 206 Partial Content\r\nContent-Length: 1\r\n\r\nX",
                            )
                            .await;
                    } else {
                        let _ = stream
                            .write_all(b"HTTP/1.1 400 Bad Request\r\nContent-Length: 0\r\n\r\n")
                            .await;
                    }
                }
            }
        });
        let url = format!("http://{addr}/video.mkv");
        assert!(probe_url(&url, std::time::Duration::from_secs(2)).await);
    }
    #[test]
    fn test_is_http_url() {
        assert!(is_http_url("http://example.com"));
        assert!(is_http_url("https://example.com/playlist.m3u8"));
        assert!(is_http_url("   https://example.com   "));
        assert!(!is_http_url("/local/path/file.m3u"));
        assert!(!is_http_url("stremio://addon.example.com"));
        assert!(!is_http_url(""));
    }

    #[test]
    fn test_filter_public_addrs_blocks_rebinding_but_allows_intentional_lan() {
        let loopback = SocketAddr::new(std::net::IpAddr::V4(std::net::Ipv4Addr::LOCALHOST), 0);
        let private = SocketAddr::new(
            std::net::IpAddr::V4(std::net::Ipv4Addr::new(192, 168, 1, 5)),
            0,
        );
        let public = SocketAddr::new(
            std::net::IpAddr::V4(std::net::Ipv4Addr::new(93, 184, 216, 34)),
            0,
        );
        assert!(filter_public_addrs("127.0.0.1.nip.io", vec![loopback]).is_empty());
        assert_eq!(
            filter_public_addrs("cdn.example.com", vec![loopback, public]),
            vec![public]
        );
        assert_eq!(
            filter_public_addrs("172.16.50.7", vec![private]),
            vec![private]
        );
        assert_eq!(
            filter_public_addrs("router.local", vec![private]),
            vec![private]
        );
        assert_eq!(
            filter_public_addrs("127.0.0.1", vec![loopback]),
            vec![loopback]
        );
        let link_local = SocketAddr::new(
            std::net::IpAddr::V4(std::net::Ipv4Addr::new(169, 254, 169, 254)),
            0,
        );
        assert!(filter_public_addrs("169.254.169.254", vec![link_local]).is_empty());
        assert_eq!(
            filter_public_addrs("127.0.0.1.", vec![loopback]),
            vec![loopback]
        );
        let mapped = SocketAddr::new(
            std::net::IpAddr::V6(std::net::Ipv6Addr::from([
                0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0xff, 0xff, 169, 254, 169, 254,
            ])),
            0,
        );
        assert!(filter_public_addrs("::ffff:169.254.169.254", vec![mapped]).is_empty());
    }

    #[tokio::test]
    async fn test_read_capped_enforces_limit() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            for _ in 0..2 {
                if let Ok((mut stream, _)) = listener.accept().await {
                    let mut buf = [0u8; 1024];
                    let _ = stream.read(&mut buf).await;
                    let _ = stream
                        .write_all(
                            b"HTTP/1.1 200 OK\r\nContent-Length: 10\r\nConnection: close\r\n\r\n0123456789",
                        )
                        .await;
                }
            }
        });
        let url = format!("http://{addr}/data");
        let client = reqwest::Client::new();

        let resp = client.get(&url).send().await.unwrap();
        assert!(read_capped(resp, 4).await.is_err());

        let resp = client.get(&url).send().await.unwrap();
        assert_eq!(read_capped(resp, 64).await.unwrap(), b"0123456789");
    }
}
