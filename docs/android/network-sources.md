# Network Sources (Android)

The Android app finds titles in three kinds of sources and searches them together. It only
ever contacts sources that are built into the upstream project or that the user configured —
it never scans the local network.

| Source | What it is | Configured by |
| --- | --- | --- |
| **Catalog providers** | MovieBox, 4KHDHub, Dramachi, Stremio-compatible addons — the same providers and code as the TUI | Built in; each can be turned off in Settings → Providers |
| **BDIX providers** | CircleFTP and DhakaFlix, HTTP media servers reachable only from Bangladeshi ISPs that peer with BDIX | Built in (upstream providers); used when reachable |
| **FTP/FTPS servers** | The user's own servers: a NAS, a media PC, an ISP's FTP server | Settings → Network → FTP servers |
| **Live TV** | M3U playlists and XMLTV guides | Added by the user in Live TV; none are bundled |

See [BDIX and FTP](bdix-ftp.md) for how BDIX detection and FTP servers work in detail.

## Unified search

The search screen sends the query to every enabled source that supports search:

* At most **three** sources are queried at a time; results appear per source as soon as each
  finishes, with its own loading, error or "skipped" state. One slow or failing source never
  blocks or cancels the others, and submitting a new query cancels the previous search.
* **Source chips** limit a search to chosen sources. A chip the user picked is always queried,
  even a BDIX provider that the last probe found unreachable.
* With no chips selected, BDIX providers are **skipped** (shown as "Not reachable on this
  network") while the last probe says they are unreachable, so searches do not wait for
  timeouts.
* Catalog results are titles (opening the details screen); FTP results are video and audio files,
  with series episodes recognised from names like `S01E02` or `1x02`, playable or downloadable
  in place.
* FTP search uses a cached index of each server (rebuilt when older than six hours, or on
  demand) instead of crawling the server for every query.
* A movies/series filter applies to catalog results; titles found on several providers are
  matched by a normalised title key (case, accents, brackets and season markers ignored).

## Playback and downloads per source

| Source | Streaming | Seeking | Downloads |
| --- | --- | --- | --- |
| Catalog providers | Through the adapter's playback session (headers stay in Rust) | Yes | Yes, resumable; DASH muxed into seekable MP4 |
| BDIX providers | Direct HTTP | Yes | Yes |
| FTP/FTPS | Loopback HTTP bridge (`REST` per seek) | When the server supports `REST STREAM` | Yes, resumable with `REST`; verified with `SIZE` |
| Live TV | HLS/progressive from the playlist | Live edge | No |

## Privacy rules for network sources

* No local-network discovery, port scanning or broadcast probing. FTP connections go only to
  hosts the user typed in.
* Credentials are sent only to the server they belong to; they are decrypted just for that
  connection and never logged.
* BDIX reachability is probed at start-up, after a network change (with a short settle delay)
  and when the user taps **Re-check BDIX** — never on a timer.
* Plain-FTP logins are allowed only after the user confirms a warning that the password travels
  unencrypted.
