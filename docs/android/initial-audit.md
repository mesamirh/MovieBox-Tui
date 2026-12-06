# Android Port — Initial Repository Audit

Status: Phase 1 deliverable for the native Android port.
Audited revision: `upstream/main` @ `b93f4fc` (crate version `0.1.30`, release tag `v0.1.30`).

This document records what the existing MovieBox-Tui code base already provides, what an
Android application can reuse directly, what blocks Android use today, and the strategy the
port follows. It deliberately describes the code as it is; nothing here assumes the Android
port has been accepted upstream.

---

## 1. What was inspected

- `README.md`, `CONTRIBUTING.md`, `CHANGELOG.md`, `Cargo.toml`, `Cargo.lock`,
  `.cargo/config.toml`, `.cargo/audit.toml`, `.githooks/pre-commit`
- `docs/architecture.md`, `docs/modules.md`, `docs/release-checklist.md`, `docs/testing.md`
- `src/lib.rs`, `src/main.rs`, `src/service.rs`, `src/proxy.rs`, `src/download.rs`,
  `src/cache.rs`, `src/config.rs`, `src/net.rs`, `src/models.rs`, `src/history.rs`,
  `src/favorites.rs`, `src/logging.rs`, `src/player.rs`
- `src/providers/**` (models, moviebox, fourkhdhub, dramachi, bdix, addons, tv)
- `src/updater/**`
- The TUI request/playback/download handlers in `src/tui/app/{requests,playback,download}.rs`
  (to find logic that lives in the presentation layer but is needed headlessly)
- Tests in `tests/` and inline `#[cfg(test)]` modules
- GitHub Actions: `ci.yml`, `release.yml`, `publish.yml`, `manifests.yml`, `pages.yml`
- Upstream issues/PRs mentioning Android, APK, Termux, Android TV

## 2. Architecture summary

MovieBox-Tui is a single crate (`moviebox-tui`, edition 2024, MSRV 1.90) that builds one
binary and one library (`moviebox_tui`). The library exposes every module publicly
(`pub mod cache, config, download, favorites, history, logging, models, net, player,
providers, proxy, service, tui, updater`).

- **Presentation**: `src/tui/**` (ratatui + crossterm). A single-threaded `App` state machine
  consumes `Action` messages from a channel; all I/O runs on the multi-threaded tokio runtime
  and reports back through `Action`s.
- **Headless engine**: `src/service.rs` (`MovieBoxService`) is a cloneable facade over all
  provider clients: `search_typed`, `details_typed`, `homepage`, `suggest`,
  `get_ext_captions`, `fetch_addon_catalog`, poster fetching, subtitle download.
- **Providers**: `src/providers/**`, each implementing `Provider` (`search`, `details`) and
  `ReleaseProvider` (`episode_streams`) over shared typed models (`CatalogItem`,
  `MediaDetails`, `Release`, `SourceMirror`, `PlaybackSource`, `ProviderError`).
- **Playback**: `src/player.rs` builds external-player commands (mpv, VLC, IINA, Android
  intent). `src/proxy.rs` ("StreamRelay") is a loopback HTTP relay for authenticated and DASH
  streams.
- **Persistence**: JSON (`config.json`, `addons_config.json`, `tv_config.json`,
  `history.json`, `favorites.json`) plus a MessagePack disk cache (`MBC1` envelope).

## 3. Module reuse classification

| Module | Terminal-independent? | Android use | Notes |
|---|---|---|---|
| `providers/models.rs` | Yes | **Reuse as-is** | Stable typed domain model; becomes the source of the Android API types. |
| `providers/moviebox` | Yes | **Reuse as-is** | Signed API client, session handling, DASH/MP4 release adaptation. |
| `providers/fourkhdhub` | Yes | **Reuse as-is** | HTML parsing + HubCloud mirror resolution (`resolve_release`). |
| `providers/dramachi` | Yes | **Reuse as-is** | |
| `providers/bdix/*` | Yes | **Reuse as-is** | Only reachable from BDIX (Bangladesh ISP) networks — not a code issue. |
| `providers/addons` | Yes | **Reuse as-is** | Stremio-protocol HTTP addons. |
| `providers/tv` | Yes | **Reuse as-is** | M3U fetch (remote + local path) and parse. No EPG support upstream. |
| `service.rs` | Mostly | **Reuse + small additions** | Lacks headless stream-list and release→playback resolution (they live in the TUI). Imports `tui::text::sanitize_language_label` (compiles fine, but couples the service to the TUI module). |
| `net.rs` | Yes | **Reuse as-is** | rustls + webpki-roots TLS (no OpenSSL, no platform verifier). Hickory DNS with public-DNS fallback. |
| `cache.rs` | Yes | **Reuse as-is** | Uses `config::cache_dir()`. |
| `config.rs` | Yes | **Reuse + small addition** | Directory resolution cannot find a writable location inside an Android app sandbox (see §6.1). |
| `history.rs`, `favorites.rs` | Yes | **Reuse as-is** | Identity/dedupe/resume rules are business logic and must not be re-implemented in Kotlin. |
| `download.rs` | Yes | **Reuse as-is** for progressive files | Pure async engine: resume, ranges, multi-segment, cancel flag. DASH download is *not* in here (see §6.4). |
| `proxy.rs` | Yes (logic) | **Reuse + refactor** | Logic is exactly what Android needs; process model is not (see §6.2). |
| `logging.rs` | Yes | **Reuse as-is** | flexi_logger to `logs_dir()`; URL/path sanitisation helpers. |
| `player.rs` | No (process spawning) | Not used | Desktop/Termux external players. The Android app uses Media3 ExoPlayer in-process, with an optional external-player intent fallback. |
| `updater/**` | No (binary swap) | Not used | Desktop self-replacement. Android uses an APK flow (separate design). `updater::verify` hashing helpers are reusable. |
| `tui/**` | No | Not used | Presentation only. Compiled into the library but not called on Android. |
| `main.rs` | No | Not used | |

## 4. Providers and Android compatibility

All providers are plain async HTTP clients over `reqwest` + rustls and contain no
terminal or desktop dependencies. The upstream release workflow already cross-compiles the
whole crate for `aarch64-linux-android` (Termux binary), so the dependency graph is known to
build for Android.

| Provider | Content | Typical stream format | Auth requirements |
|---|---|---|---|
| MovieBox | Movies, series, anime, Asian dramas (home feed + search) | MPEG-DASH (`.mpd`, fMP4 `.m4s` segments) and progressive MP4 | CloudFront signed cookies / `Edge-Cache-Cookie`, `User-Agent`, `Referer` |
| 4KHDHub | Movies, series (high bitrate) | Progressive MKV/MP4 via resolved HubCloud/HubDrive mirrors | Mirror-specific headers |
| Dramachi | Asian dramas | Provider-specific direct URLs | Referer/UA |
| BDIX CircleFTP / DhakaFlix | Movies, series | Progressive files over HTTP | None; requires BDIX network |
| Addons (Stremio protocol) | Depends on user-installed addons | Direct/HLS URLs; torrents are filtered | `behaviorHints.proxyHeaders` |
| Live TV | User-supplied M3U playlists | Mostly HLS (`.m3u8`), some MPEG-TS | Usually none |

Live reachability from the development host is recorded in §9.

## 5. Authenticated streaming: how it works today

1. A provider returns `Release`s whose `SourceMirror`s carry `resolver_url` + `headers`
   (e.g. MovieBox cookies, UA, Referer).
2. The TUI turns the selected release into a `PlaybackSource { url, headers, subtitle,
   max_height }` — directly for MovieBox/Addons/Dramachi/BDIX, via
   `FourKHdHubClient::resolve_release` for 4KHDHub (`src/tui/app/playback.rs`).
3. At launch (`launch_player`): **every DASH URL is routed through StreamRelay for every
   player** (mpv included); non-DASH URLs go straight to header-capable players (mpv/IINA)
   with headers passed as arguments.
4. StreamRelay (`src/proxy.rs`):
   - binds `127.0.0.1:0`, serves `/https/<host>/<path>` routes, and refuses any host other
     than the stream host or the subtitle host (SSRF / header-leak guard, fail-closed);
   - forwards all auth headers only to the stream host, and only `User-Agent`/`Referer`
     elsewhere (`should_forward_header`);
   - rewrites DASH manifests so segment URLs route through the relay, prunes
     representations above `max_height`, can inject a subtitle AdaptationSet;
   - fetches `.m4s` segments as parallel 95 KB `Range` sub-requests, prefetches the next
     segments, and caches recent segments in RAM. The CHANGELOG explains why: the MovieBox
     CDN (Alibaba Tengine) rate-limits every request after 96 KB, and chunking cuts segment
     fetch time from ~3.1 s to ~0.29 s.

Consequence for Android: ExoPlayer *could* send headers itself, but it would hit the
per-request rate limiter on DASH segments and lose the `max_height` pruning. The correct
Android design mirrors the desktop rule: **DASH through an in-process StreamRelay; other
streams directly to ExoPlayer with scoped headers.**

## 6. Android compatibility blockers

### 6.1 Directory resolution (blocker)
`config_dir()/data_dir()/cache_dir()` fall back through `dirs`, XDG variables, `$PREFIX`
(Termux) and `$HOME`. Inside an Android app process none of those resolve to a writable,
app-private location. Environment overrides exist (`MOVIEBOX_CONFIG_DIR`,
`MOVIEBOX_DATA_DIR`, `MOVIEBOX_CACHE_DIR`), but `std::env::set_var` is `unsafe` in edition
2024 and racy in a process that already runs many ART threads.
**Fix:** a small programmatic override (`config::set_directory_overrides`) consulted before
the environment. Desktop behaviour is unchanged when it is not called.

### 6.2 StreamRelay process model (blocker)
`proxy::spawn_sidecar` re-executes `current_exe()` with `--proxy-for-vlc`; on Android the
current executable is `app_process`, so this cannot work. `run_sidecar` also contains a
watchdog that calls `std::process::exit(0)` after 10 idle minutes — running it in-process
would kill the Android app.
**Fix:** split `run_sidecar` into (a) a reusable server core that runs inside an existing
tokio runtime and stops on a shutdown signal and (b) the existing sidecar entry point
(bind, print `PORT`, idle-exit watchdog, serve). The relay logic itself is reused verbatim.

### 6.3 Stream resolution lives in the TUI (design gap)
The per-provider `episode_streams` dispatch (`src/tui/app/requests.rs`) and the
release→`PlaybackSource` decision tree (`src/tui/app/playback.rs`) are inside `App`.
**Fix:** add headless `MovieBoxService::episode_streams_typed` and
`MovieBoxService::resolve_playback` helpers (additive; the TUI can adopt them later).

### 6.4 DASH downloads depend on desktop binaries (blocker for DASH-only titles)
Progressive downloads use the pure-Rust engine in `download.rs`, which works on Android.
DASH downloads shell out to `yt-dlp` + `ffmpeg`, which are not available to an Android app.
**Fix (Android-only):** download the selected DASH video/audio representations through the
same chunked StreamRelay fetch path and remux them on-device with Android `MediaMuxer`
(no bundled ffmpeg). Progressive releases keep using `download.rs` unchanged.

### 6.5 Home feed sections are flattened (feature gap)
`moviebox_homepage_json_to_catalog` returns one de-duplicated flat list and drops group
titles. A row-based Android home screen needs the titled groups.
**Fix:** an additive adapter that returns titled sections, sharing the existing per-subject
parser.

### 6.6 TV playlist persistence lives in the TUI (minor)
`tv_config.json` (a JSON array of URLs/paths) is loaded/saved by private `App` methods.
**Fix:** move load/save next to `load_addons`/`save_addons` in `config.rs` so all front
ends share one format.

### 6.7 Not blockers, but noted
- **DNS**: Hickory's `system-config` reads `/etc/resolv.conf`, which does not exist on
  Android, so the resolver uses the public-DNS fallback (Cloudflare/Google/Quad9). This is
  identical to today's Termux behaviour and works on normal networks; it bypasses Android
  Private DNS. Documented as a known behaviour; possible follow-up: use the platform
  resolver as primary on Android.
- **TLS**: webpki-roots (bundled Mozilla roots); user-installed CAs are ignored.
- **`is_termux_environment()`** returns `true` for every `target_os = "android"` build. On the
  app path it only influences subtitle/download default directories, which the app always
  overrides explicitly.
- **Binary size**: the library links the whole crate; unused TUI code is removed by LTO.
  Feature-gating the TUI behind a default `tui` feature is a possible upstream follow-up,
  not a requirement.
- **EPG**: not implemented upstream (no XMLTV / `url-tvg` handling).

## 7. Persistence model

| Data | Owner | Location | Android plan |
|---|---|---|---|
| Settings (`config.json`) | Rust `config.rs` | config dir | Reuse for shared settings (provider toggles, download dir); Android-only preferences in DataStore. |
| Favorites (`favorites.json`) | Rust `FavoritesManager` | data dir | Reuse via the Android API. |
| Watch history / progress (`history.json`) | Rust `HistoryManager` | data dir | Reuse via the Android API; ExoPlayer reports progress. |
| TV playlists (`tv_config.json`) | TUI `App` | config dir | Reuse format via `config.rs`. |
| Addons (`addons_config.json`) | Rust `config.rs` | config dir | Reuse. |
| Provider cache (`*.cache`, MBC1) | Rust `cache.rs` | cache dir | Reuse (Android cache dir, clearable by the OS). |
| Download queue/state | — | — | New: Room database with versioned migrations. |
| Search history, TV favourites/recents | — | — | New: Room database. |

Upstream evolves its JSON schemas with `#[serde(default)]` and rotates unreadable files to
`*.corrupt.<ts>` instead of deleting them. The Android port keeps that mechanism and adds a
pre-upgrade backup of the JSON files plus Room migrations for Android-only tables.

## 8. Existing Android support upstream

- A Termux CLI binary (`aarch64-linux-android`) is built and published by `release.yml`.
- `PlayerKind::AndroidIntent` launches the system chooser from Termux, using StreamRelay for
  header-protected streams.
- No native Android application, Gradle project, JNI/FFI layer or APK pipeline exists in the
  repository, its branches, or open pull requests.
- Maintainer stance (issue #136): terminal apps on Android TV are not supported; users were
  pointed to dedicated TV apps. A native app is therefore a new direction that must be
  proposed, not assumed. A proposal issue ("Proposal: Native Android Application and APK
  Support") has been drafted for the maintainer; it has not been submitted yet.

## 9. Baseline verification on the development host

Recorded on 2026-12-06 with Rust 1.90.0 (the CI-pinned toolchain) on Linux x86_64
(Ubuntu 24.04, datacenter host in Germany), before any change was made.

| Gate | Result |
|---|---|
| `cargo fmt --check` | pass |
| `cargo clippy --all-targets --all-features --locked -- -D warnings` | pass |
| `cargo test --all-features --locked --no-fail-fast` | **561 passed, 0 failed, 15 ignored** (the ignored ones are the opt-in live suite) |

Environment note: with an X11 `DISPLAY` exported (an SSH session with X forwarding), one
pre-existing unit test, `tui::app::playback::tests::test_explicit_player_incompatible_does_not_launch_alternative`,
fails because player resolution changes when a graphical display is detected. It passes
with `DISPLAY` unset. This is an upstream test-isolation issue, unrelated to the port.

Opt-in live suite (`--test live_stream_verification -- --ignored`): 9 passed, 6 failed.
The 6 failures need `mpv`/`yt-dlp` binaries that are not installed on the host, or assert
a < 3 s caption latency that a European host does not meet. None indicate a provider fault.

Live probing of the shared engine from the same host (tool:
`android/rust/moviebox-android/examples/explore.rs`, which prints only hosts and header
*names*):

- **MovieBox home feed** (`tab-operating`): ~30 titled groups. `BANNER` (featured items with
  a wide `image` and a `subject`), `RANKING_LIST_MULTI_TAB` ("Trending Movies", "Trending TV
  Series"; items under `rankingListData.items[].subjects[]`, which the flat upstream adapter
  does not read), `SUBJECTS_MOVIE` rows ("Top Anime", "Original K-Dramas", "Hollywood", …),
  `CUSTOM` rows, `APPOINTMENT_LIST` ("Coming Soon"), plus non-content groups (`SPORT_LIVE`,
  `SINGLE_IMAGE`, `FILTER`).
- **MovieBox movie**: progressive MP4 releases (HEVC, `User-Agent` only, HTTP 200) and a
  DASH release (`Referer` + `User-Agent` + `Cookie`). The MPD is static, duration-based
  `SegmentTemplate` (5 s fMP4 segments), HEVC video at 1080/720/480 + AAC-LC audio.
- **MovieBox series**: DASH HEVC episodes with the same cookie set.
- **4KHDHub**: MKV releases (up to 4K HDR/DV HEVC, DTS-HD MA / DDP 5.1 audio, 20–70 GB)
  behind mirror resolvers. Many phones have no DTS decoder → external-player fallback.
- **Dramachi**: MKV releases; the media CDN refused TCP connections from this host
  (provider/network-side, not a code issue).
- **BDIX**: unreachable outside Bangladeshi ISP networks, as documented upstream.

## 10. Implementation strategy

1. **No rewrite.** Providers, models, caching, history, favorites, the download engine and
   StreamRelay are reused from the upstream crate.
2. **Minimal, additive shared-code changes** (§6.1–6.3, 6.5, 6.6), each small, tested, and
   useful to the TUI as well. They are suitable for a separate, independently reviewable PR.
3. **A separate adapter crate** (`android/rust`, crate `moviebox-android`) depends on the
   upstream crate by path and exposes a *stable, versioned* Android-facing API through
   UniFFI. It owns its own Cargo workspace and lockfile so that upstream CI, `cargo audit`,
   `cargo package` and Dependabot are unaffected.
4. **No secrets cross into Kotlin.** Releases are held in a Rust-side registry and referenced
   by opaque handles; DASH playback is served by an in-process StreamRelay bound to
   `127.0.0.1`.
5. **Native Kotlin/Compose application** under `android/` (Media3 ExoPlayer, WorkManager,
   Room, DataStore, Storage Access Framework).
6. **Upstream synchronisation** is automated by a workflow that merges `upstream/main` into a
   dated `sync/upstream-YYYYMMDD` branch, classifies the changed files, and runs the Rust and
   Android gates before anything reaches the integration branch.

---

## 11. Outcome of the blockers (updated after implementation)

| Blocker | Resolution |
| --- | --- |
| 6.1 Directory resolution | `config::set_directory_overrides()` (consulted before env vars; unused by the TUI) |
| 6.2 StreamRelay process model | `proxy::StreamRelay` runs in-process with a shutdown handle; the sidecar keeps working for desktop players |
| 6.3 Stream resolution in the TUI | Typed `service::episode_streams_typed` / `resolve_playback` used by the adapter |
| 6.4 DASH downloads | The adapter downloads DASH segments itself (resumable) and muxes a seekable fragmented MP4 with a `sidx` index — no ffmpeg or desktop binary. Validated on a real 58-minute title with `ffprobe` and seeks at 0/30/58 minutes |
| 6.5 Home feed sections | `providers::moviebox::adapt::moviebox_homepage_json_to_sections` + `service::homepage_sections` |
| 6.6 TV playlist persistence | `config::load_tv_playlists` / `save_tv_playlists`, used by both front ends |

See [Architecture](architecture.md) for the full list of shared-code changes and
[Testing](testing.md) for what has been verified.
