# Android Testing

This page lists every test suite of the Android port, says plainly whether each one uses
mocks, real code on a desktop host, or real external services, and records the latest results.
Nothing here claims more than was actually run.

## How to run everything

```sh
# Upstream gates (unchanged by the port; CONTRIBUTING.md)
cargo fmt --check
cargo clippy --all-targets --all-features --locked -- -D warnings
cargo test --all-features --locked            # use `env -u DISPLAY` if your desktop sets DISPLAY

# Rust adapter + FTP source
cd android/rust
cargo fmt --all --check
cargo clippy --workspace --all-targets --locked --features moviebox-ftp/mock-server -- -D warnings
cargo test --workspace --locked --features moviebox-ftp/mock-server

# Kotlin/Android unit tests (JVM + Robolectric) and the APK
cd android
./gradlew testDebugUnitTest assembleDebug
./gradlew :core:testDebugUnitTest -Pmoviebox.liveTests=true   # also hit the real MovieBox API

# Script tests
python3 -m unittest discover -s android/scripts -p "test_*.py"

# Real FTP/FTPS server (see bdix-ftp.md)
python3 android/scripts/ftp-test-server.py /tmp/ftp/root &
cargo run --manifest-path android/rust/Cargo.toml -p moviebox-android --example ftp_probe -- 2121 2122 /tmp/ftp/root /tmp/ftp/work
```

CI runs all of these except the live-provider tests (see `.github/workflows/android-build.yml`).

## Suites and what they really exercise

| Suite | Count | Kind | Covers |
| --- | --- | --- | --- |
| Upstream crate (`cargo test`) | 574 (+15 ignored upstream network tests) | Real code, offline fixtures | Providers, parsing, search, stream resolution, downloads, subtitles, cache, config, history, favourites, proxy/StreamRelay, new shared APIs |
| `moviebox-android` unit tests | 67 | Real code, local fixtures and temp dirs | Error mapping and URL redaction, panics → typed errors and cancellation aborting native tasks, playback handles (headers never exposed, scoped to their host), fMP4/`sidx` muxing, resume position across sessions and same-name variants, Stream info manifest summaries (single/multi-period, live-style, per-track and per-quality timelines), 15-minute sample detection (declared DASH/HLS length vs. title runtime, runtime formats, HLS master/media playlists), DASH manifest parsing/segment templates/resume layout, download release order (sample fallback, tie-breaking, notes) and progress/pause control, update metadata validation (including the release script's output), XMLTV guides (offsets, gzip, playlist EPG header), FTP error mapping/password redaction/bridge playback, progress rules, log-level cap |
| `moviebox-ftp` | 30 (19 unit, 11 integration) | Integration tests use an **in-process mock FTP server** | Listing parsers, PASV/EPSV and the NAT rule, REST/SIZE fallbacks, TLS pinning helpers, bridge ranges, resume, retries, timeouts, authentication errors |
| `:core` JVM tests | 7 (1 live, skipped by default) | **Real native library** built for the host, loaded through JNA | FFI loading, version info, provider keys, typed exceptions, favourites/progress persisted through the Rust stores; the live test searches the real MovieBox API when enabled |
| `:data` (Robolectric) | 12 | Real Room/DataStore on Robolectric; software AES key instead of the Keystore | Migration 1→2 with real rows and schema validation, backup-before-migrate, settings persistence, AES-GCM secrets, FTP passwords never stored in plaintext (database file scanned) |
| `:player` | 4 | JVM + OkHttp MockWebServer | Auth headers sent only to the stream host, subtitle MIME types, media-item construction |
| `:downloads` | 3 | JVM | FTP file names cannot escape the download folder |
| `:app` | 33 | Pure Kotlin (virtual time) and Robolectric with a real `NavHost`, a real ExoPlayer, a real Activity window and Compose UI | Unified search concurrency limit, failure isolation, BDIX skip, cancellation, cross-provider title matching; bottom-bar navigation (Home after Home's search shortcut, per-tab state); double-tap seek streaks; previous/next episode across seasons and the player buttons driving them; keep-screen-on rules and window flag; ordered progress saves that survive the player closing; the screen lock blocking touches until Unlock; subtitle menu labels; keyframe seeking; swipe/pinch rules, player-window brightness and media volume, Fit/Stretch/Crop cycling; downloads multi-select, delete selected, delete all and cancel |
| Python scripts | 10 | Temporary git repositories | Sync-report categories A–D, signature diffing, release-metadata format shared with the Rust updater |
| FTP interop (`ftp_probe`) | 22 checks | **Real FTP/FTPS server** (pyftpdlib) on loopback | See [BDIX and FTP](bdix-ftp.md#testing) |

## Manual verification with real services

These were run by hand against live services from a desktop host (not in CI, because they depend
on third-party availability):

* **Provider exploration** (`examples/explore`): the live MovieBox home feed and movie/series
  stream listings (progressive and DASH), 4KHDHub releases; Dramachi's CDN refused connections
  from the host (provider/network side). Details in the [initial audit](initial-audit.md).
* **DASH download** (`examples/download_probe`, `dash_diag`): a full 58-minute MovieBox DASH title
  downloaded and muxed by the adapter; `ffprobe` reports HEVC video + AAC audio, duration
  3500.3 s, and decoding after seeks to 0, 30 and 58 minutes succeeds.
* **BDIX probe**: run from a non-BDIX network, correctly reports both providers unreachable.
* **15-minute samples** (2026-12-09, temporary probe, not kept): `findSamples` and Stream info
  against live MovieBox answers from the host — a DASH movie (2:23:33, details runtime "2h 35m"),
  an HLS movie (2:23:00 measured from its playlist) and a series episode (DASH 35:16, no runtime
  in its details). None was flagged; each check took about 0.1 s. MovieBox sent the host
  full-length streams, so a real sample was only observed on a user's phone (Stream info: static
  DASH, `Length: 15:00`, 720p/480p, one period); its detection is covered by unit tests built
  from that report, not by a live run.

## Build verification

* Debug APK for `arm64-v8a` builds (≈70 MB; not minified, so it carries the full Material icon set).
* Release configuration builds with R8 and resource shrinking (≈24.5 MB for `arm64-v8a`); the
  dex keeps all UniFFI/JNA classes and members the bindings need; APK signature v2 verified with
  a throwaway key; all native libraries have 16 KB-aligned segments and the APK passes
  `zipalign -P 16` (required for 16 KB-page devices).
* The Rust adapter cross-compiles for `arm64-v8a`, `armeabi-v7a` and `x86_64`.

## Not verified (environment limits)

Be clear about these before relying on the app:

* **No device or emulator run.** The development host has no KVM, so the APK was not launched
  on an emulator, and no physical device was available to the porter. Instrumented
  (`androidTest`) tests, UI navigation, real ExoPlayer playback, picture-in-picture, WorkManager
  foreground downloads, MediaStore/SAF export, notification permission flow and the
  `PackageInstaller` update flow are therefore **untested on Android**. Their logic is
  unit-tested where possible, and the native library they rely on is tested on the host.
* **The release APK was inspected, not executed.** R8 keep rules were checked by reading the dex.
* **BDIX** was never tested from a BDIX-connected ISP.
* **Live provider behaviour** changes over time; the live checks above reflect the date below.

## Latest results — 2026-12-06 (Linux x86_64 host, Rust 1.90.0, JDK 21)

| Gate | Result |
| --- | --- |
| Upstream `cargo fmt --check` | ✅ pass |
| Upstream `cargo clippy --all-targets --all-features --locked -- -D warnings` | ✅ pass |
| Upstream `cargo test --all-features --locked` | ✅ 574 passed, 0 failed, 15 ignored |
| Adapter fmt / clippy `-D warnings` | ✅ pass |
| Adapter tests (re-run 2026-12-09 for 0.1.5) | ✅ 67 + 30 passed |
| Gradle `testDebugUnitTest` (re-run 2026-12-09 for 0.1.5) | ✅ 66 tests: 65 passed, 1 skipped (live) |
| Gradle `assembleDebug` / R8 `assembleRelease` | ✅ built |
| Python script tests | ✅ 10 passed |
| FTP interop against pyftpdlib | ✅ 22/22 checks, 4 consecutive runs |
