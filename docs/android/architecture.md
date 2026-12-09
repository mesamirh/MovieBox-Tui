# Android Architecture

The Android app is a native Kotlin/Jetpack Compose front end over the **same Rust core** the
terminal UI uses. It is not a terminal wrapper: there is no Termux, tmux, shell or bundled
terminal. Provider logic, stream resolution, history, favourites, playlists and caching stay in
the upstream `moviebox_tui` crate; Android adds a thin, versioned FFI adapter and platform code
(playback, downloads, storage, notifications, updates).

```
┌────────────────────────────── :app (Compose, Material 3) ───────────────────────────────┐
│ Home · Search · Details · Player · Live TV · Library · Downloads · Settings · About      │
│ ViewModels (StateFlow)          NetworkMonitor (BDIX)          UpdateManager (APK)      │
└───────────────┬──────────────────────────────┬──────────────────────────┬────────────────┘
        :data (repositories)            :player (Media3)          :downloads (WorkManager)
   Room · DataStore · Keystore     ExoPlayer, HLS/DASH, PiP,      foreground dataSync worker,
                                   scoped auth headers            MediaStore/SAF export
                └──────────────────────────────┬──────────────────────────┘
                                   :core — UniFFI Kotlin bindings + JNA
═══════════════════════════════════════ FFI boundary ═══════════════════════════════════════
                 android/rust/moviebox-android (adapter, Android API 1.0.0)
                 owned tokio runtime · typed errors · opaque playback handles
                 StreamRelay (DASH) · fMP4 muxer · resumable downloads · FTP bridge
              ┌───────────────────────────────┴───────────────────────────────┐
     moviebox_tui (upstream crate: providers, service,                moviebox-ftp
     config, history, favourites, cache, proxy, TV)             (FTP/FTPS source, suppaftp)
```

## Repository layout

| Path | Contents |
| --- | --- |
| `android/rust/` | Separate Cargo workspace (excluded from the root workspace) |
| `android/rust/moviebox-android/` | The Android-facing adapter crate (`cdylib`, UniFFI proc-macros) |
| `android/rust/moviebox-ftp/` | FTP/FTPS client source: sessions, TLS pinning, index, HTTP bridge, resumable transfer, mock server |
| `android/rust/uniffi-bindgen/` | Pinned binding generator used by the Gradle build |
| `android/core/` | Builds the native library with cargo-ndk, generates Kotlin bindings, exposes `NativeCore` |
| `android/data/` | Room database, DataStore settings, Keystore-encrypted secrets, repositories |
| `android/player/` | Media3 integration: media items, scoped request headers, external player hand-off |
| `android/downloads/` | WorkManager queue, notifications, export to shared storage |
| `android/app/` | Compose UI, navigation, playback activity, update manager, network monitor |
| `android/scripts/` | Release metadata, upstream-sync report, local FTP test server |
| `android/upstream-version.json` | Upstream commit/version the port is built on, plus API versions |
| `android/version.properties` | Android `versionName` (the `versionCode` is derived from it) |

## The adapter (Android API)

`moviebox-android` is the only crate Kotlin talks to. Its exported surface is the **Android
API**, versioned separately from both the upstream crate and the APK (see
[Versioning](versioning.md)). Kotlin never sees upstream internals such as provider structs,
cookie jars or proxy state; when upstream changes those, only the adapter changes.

* **Runtime.** The adapter owns a multi-threaded tokio runtime. Every exported `async fn`
  becomes a Kotlin `suspend fun`; cancelling the coroutine drops the Rust future
  (`AbortOnDrop`), which closes sockets and stops transfers.
* **Errors.** All failures map to one `CoreError` enum (`Network`, `RateLimited`, `NotFound`,
  `Parsing`, `Unavailable`, `InvalidInput`, `Storage`, `Cancelled`, `Internal`,
  `AuthenticationFailed`, `UntrustedCertificate`) with user-facing text. URLs with signed query
  strings are redacted before they reach messages or logs.
* **Playback handles.** Resolving a stream returns an opaque session that exposes only a
  loopback URL. Authentication headers and cookies required by providers stay inside Rust; the
  player sends requests to the local relay, which adds them.
* **DASH.** MovieBox serves DASH whose CDN throttles requests larger than about 96 KB. The
  upstream `StreamRelay` (now reusable as a library type) fetches 95 KB windows and serves a
  regular stream to ExoPlayer. Downloads of DASH titles are muxed into a single fragmented MP4
  with a `sidx` index so the file seeks in any player.
* **Downloads.** Resumable, verified against the expected size, paused/cancelled through a
  shared `DownloadControl` object that the Android worker polls for progress.
* **FTP.** See [BDIX and FTP](bdix-ftp.md): an FTP→HTTP loopback bridge lets ExoPlayer stream
  and seek FTP files; downloads resume with `REST`.

## Data ownership

| Data | Owner | Location |
| --- | --- | --- |
| Config, watch history, favourites, TV playlists, addons | Upstream JSON stores (same format as the TUI) | `files/moviebox/{config,data}` via `config::set_directory_overrides` |
| Provider caches, posters, home feed | Upstream cache | `cache/moviebox` |
| Download queue, search history, TV favourites/recents, FTP servers | Room (`moviebox.db`) | app database |
| App settings (quality, subtitles, theme, update channel, …) | DataStore | `datastore/app_settings.preferences_pb` |
| FTP passwords | Android Keystore AES-256-GCM key; only ciphertext in Room | Keystore + app database |
| Downloaded media | User files | `Android/data/<app>/files/Movies/MovieBox` (optionally exported to `Movies/` or a chosen folder) |
| Pending APK updates | Update manager | `files/updates` (cleared before each download) |

Downloaded media never lives in a directory the updater clears, and an app update never
touches it. See [Data Migrations](migrations.md).

## Main flows

**Browse and search.** `HomeViewModel` loads the MovieBox home feed (featured, rankings, rows)
through the adapter, with a 1-hour fresh / 7-day stale cache so the screen works offline.
Search fans out to every enabled provider and FTP server with at most three requests in flight,
shows results per source as they arrive, and skips BDIX providers that are unreachable on the
current network (see [Network Sources](network-sources.md)).

**Playback.** Details → choose release/quality → `resolvePlayback` returns a session with a
loopback URL, subtitle tracks and the content type. `PlayerActivity` builds a Media3 `MediaItem`
(HLS, DASH, progressive), attaches subtitles, applies the saved speed/quality, supports
picture-in-picture, and records watch progress back to the upstream history store so the TUI and
the app share the same "continue watching" rules. For some titles MovieBox serves the HD
(DASH/HLS) qualities as 15-minute samples while the plain-file qualities are complete; before
playing, the adapter's `findSamples` compares the length each manifest/playlist declares with the
title runtime from its details (`samples.rs`), and `StreamChoice` then plays the nearest
full-length quality instead, says so, marks samples in the quality menu, and continues a sample
the viewer picked in a full-length quality when it ends. Downloads skip samples the same way. The player holds one episode at a time;
`EpisodeAwarePlayer` makes the previous/next buttons (and media-session commands) open the
neighbouring episodes, fetching the series' episode list when playback started from "Continue
watching". Taps go through `TapSeekGestures`: double-tap left/right seeks 10 s and every further
tap in the streak adds 10 s (MX Player style), double-tap in the middle plays/pauses. The lock
button puts a `LockedOverlay` on top that blocks every touch and the Back gesture until Unlock
is tapped. `KeepScreenOn` sets the window's keep-screen-on flag only while playing or buffering.
Progress saves go through the app-scoped `ProgressWriter` (in order, never cancelled when the
player closes), including one right after every seek; resuming reads the exact title's entry
first and only then the newest same-name entry. `VideoGestures` adds MX-style swipes (left half:
brightness of the player window only, right half: media volume; swipes starting at the top or
bottom edge are left to the system) and pinch to switch Fit ↔ Crop; the size button cycles
Fit / Stretch / Crop and the choice is remembered in settings.

**Downloads.** `DownloadScheduler` stores the request in Room and enqueues a unique
`DownloadWorker` (WorkManager, foreground `dataSync` service, optional Wi-Fi-only constraint).
A `DownloadSlots` semaphore enforces the user's concurrency limit. Progress, pause, resume,
retry and cancel are reflected in Room and in the notification. Completed files can be exported
to shared storage through MediaStore or the Storage Access Framework.

**Live TV.** M3U playlists and XMLTV guides the user adds are parsed by the upstream TV module;
favourites and recents live in Room. No playlists are bundled.

**Updates.** Optional, user-initiated APK updates from GitHub Releases with SHA-256,
package-identity and signing-certificate checks, installed through `PackageInstaller` with the
system confirmation dialog (see [Release Process](release-process.md)).

## Changes to shared upstream code

The port keeps upstream behaviour unchanged for the TUI. These shared changes were necessary
and are covered by upstream tests:

| File | Change | Why |
| --- | --- | --- |
| `src/config.rs` | `DirectoryOverrides` + `set_directory_overrides()`; `load_tv_playlists()` / `save_tv_playlists()` | Android has no XDG/home directories; TV playlists were only reachable through TUI state |
| `src/tui/app/mod.rs` | TV playlist load/save now calls the `config` functions | Same storage logic for both front ends |
| `src/proxy.rs` | `StreamRelay` (start/stop in-process, shared accept loop) next to the existing sidecar | The DASH relay ran only as a child process |
| `src/service.rs` | `homepage_sections`, `episode_streams_typed`, `resolve_playback` | Typed equivalents of logic previously inlined in TUI handlers |
| `src/providers/moviebox/adapt.rs` | Home-feed section model and parser | The home feed was only rendered by the TUI |
| `src/providers/bdix/mod.rs` | `probe_reachability()`; the TUI now calls it | One BDIX probe for both front ends |
| `Cargo.toml` | `exclude = ["android/"]` | Keeps `cargo package` and the root workspace free of Android files |

## Privacy and security

* No analytics, tracking or crash reporting. Network traffic goes only to providers the user
  enables, playlists/servers the user adds, and GitHub (update checks, if enabled).
* Logs are local, contain no request headers, cookies or passwords, and are shared only when
  the user taps "Share logs". Trace-level logging is capped off because the FTP library traces
  raw control commands.
* Permissions: `INTERNET`, `ACCESS_NETWORK_STATE`, `FOREGROUND_SERVICE`(+`_DATA_SYNC`),
  `POST_NOTIFICATIONS` (asked when the first download starts), `REQUEST_INSTALL_PACKAGES`
  (updates; Android still asks the user to allow it). No storage, location or contacts
  permissions.
* Cleartext HTTP is permitted because several providers, IPTV playlists and FTP→HTTP loopback
  require it; TLS uses the system trust store, and FTPS certificates are pinned explicitly.
