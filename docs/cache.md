# Binary Cache & Storage

MovieBox-TUI caches responses and posters on disk using MessagePack.

## Cache Directory

- Linux / macOS / Termux: `~/.cache/moviebox-tui/`
- Windows: `%LOCALAPPDATA%\MovieBox-Tui\cache\`

Override with the `MOVIEBOX_CACHE_DIR` environment variable.

## Binary Cache Architecture

Cache files use a structured MessagePack envelope preceded by a 4-byte magic signature (`MBC1`):

```text
[ 0x4D 0x42 0x43 0x31 ] [ MessagePack Encoded Envelope ]
```

The envelope stores the expiration timestamp (`expires_at: u64`) alongside the serialized payload. On read, if the current time exceeds `expires_at` or the file age exceeds the TTL, the cache is invalidated and refetched.

## Cache TTLs

| Namespace | TTL | Description |
| :--- | :--- | :--- |
| `homepage` | 1 Hour | Trending, popular, and curated `/browse` feeds |
| `search` | 24 Hours | Search query results per provider |
| `details` | Dynamic (CloudFront TTL) | Subject details, cast, and signed cookies (matches upstream cookie expiry, 1h–24h) |
| `streams` | Dynamic (Cookie Expiration) | Stream and DASH manifest URLs (matches `CloudFront-Policy` / `Edge-Cache-Cookie` `:t=`, 1m–2h) |
| `captions` | 24 Hours | External subtitle lists (primary + sibling dubs, prefetched on Details load) |
| `posters` | 30 Days | Downscaled poster thumbnail buffers |
| `tv` | 24 Hours | Remote M3U playlist text snapshots |

## Durability & Safety

- Cache writes go to a temporary sidecar file (`.tmp-<pid>-<stamp>`) and rename atomically to the destination so interrupted writes do not corrupt cache files.
- Stale cache entries older than 7 days are removed by a background worker at startup.
- Open `/settings` -> Maintenance -> Clear Disk Cache to wipe all cached files, images, and playlist snapshots immediately.
