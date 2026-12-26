# Streaming Providers

MovieBox-TUI searches and streams media across multiple independent providers.

## Available Providers

| Provider | Description |
| :--- | :--- |
| **MovieBox** | Primary streaming catalog with multi-language audio, seasons, and subtitles. |
| **4KHDHub** | High-bitrate 4K UHD and 1080p releases with fast CDN mirrors. |
| **Dramachi** | Asian dramas and series catalog. |
| **CircleFTP** | High-speed local BDIX mirror (Bangladesh ISPs). |
| **DhakaFlix** | Local BDIX media indexer (Bangladesh ISPs). |
| **Addons** | Community Stremio HTTP addons (Cinemeta catalog and streams). |

## Switching Providers

- Press `Ctrl+P` on the home screen to switch to the next provider.
- Click the provider badge in the search bar (or press `Enter` on it) to open the provider selection menu.
- Open `/settings` -> Content Modes -> Streaming Sources to toggle providers on or off.

## BDIX Network Detection

If you are connected through a Bangladeshi ISP supporting BDIX:
- MovieBox-TUI automatically tests local BDIX mirrors on startup and enables them if reachable.
- You can manually re-test your connection anytime via `/settings` → **Maintenance** → **Re-check BDIX Network**.

## Provider Architecture (For Developers)

All providers implement a shared Rust trait in `src/providers/`:

```rust
pub trait Provider: Send + Sync {
    fn id(&self) -> ProviderKind;
    fn capabilities(&self) -> ProviderCapabilities;
    async fn search(&self, query: &str, page: usize) -> Result<Vec<CatalogItem>, ProviderError>;
    async fn details(&self, id: &str) -> Result<MediaDetails, ProviderError>;
}
```

New providers implement `Provider` (including `episode_streams` for multi-mirror releases), then register in `src/service.rs`. Responses are cached as MessagePack envelopes.

### MovieBox CDN Manifest & Failover Resolution

MovieBox CDN stream entries parse signed `CloudFront-Policy` and `Edge-Cache-Cookie` tokens to find stream roots. The manifest resolver accepts only `/dash/` resources. Unhosted legacy `/hls/` cookie targets are dropped to prevent 404 failures during playback or downloads.

When upstream APIs return placeholder deprecation notices, MovieBox-TUI automatically queries the `/resource-position/v2` failover endpoint with scoped episode resolution to recover genuine signed MP4 streams, omitting the DASH Referer to prevent CDN HTTP 429 throttling.

For geo-blocked regions, MovieBox requests try standard headers first so unblocked regions receive full-resolution streams, then fall back to `cloudfront-viewer-address: 0.0.0.0:443` on HTTP `403` and remember the fallback per client.

### 4KHDHub Domain Failover & Preflight

4KHDHub automatically fails over across known mirror domains (`4khdhub.lol`, `4khdhub.fans`, `4khdhub.dad`, `4khdhub.one`) and tracks canonical redirects. HubCloud extraction forwards `Referer` headers, unwraps `play4u` links, filters out archives and UI noise links, and runs magic-byte preflight sniffing with readable upstream error reporting.
