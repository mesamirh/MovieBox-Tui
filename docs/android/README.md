# MovieBox-Tui for Android

A native Android app (Kotlin, Jetpack Compose, Media3) built on the same Rust core as the
terminal UI. It runs like any other Android app — no Termux, terminal, tmux or root.

**Features:** home feed, search across providers and your own FTP servers, details with
seasons and episodes, built-in player (HLS/DASH, subtitles, quality, speed, picture-in-picture,
resume, double-tap seeking, swipe for volume and brightness, Fit / Stretch / Crop with pinch
to zoom, Stream info for diagnosing a stream, previous/next episode across seasons, MX-style screen lock,
automatic full-length quality when MovieBox serves HD only as a 15-minute sample), resumable downloads with
notifications, multi-select and delete-all, Live TV from your M3U/XMLTV playlists,
favourites and watch history shared in format with the TUI, BDIX provider detection, FTP/FTPS
servers with streaming and downloads, and optional verified in-app updates.

**Status:** a proposed contribution, not yet accepted upstream. Built and tested on a Linux
development host (see [Testing](testing.md) for exactly what was and was not verified); CI
workflows are included. Release APKs would be published on the Releases page under `android-v*`
tags once the maintainer accepts the work.

## Known limitations

* Not yet exercised on a physical device or emulator — see [Testing](testing.md#not-verified-environment-limits).
* Stremio-protocol addons are used when present in the shared config, but the app has no screen
  to add or remove them yet.
* FTP: passive mode and explicit TLS only (no active mode, implicit FTPS or SFTP).
* BDIX providers were not tested from a BDIX network.
* Some 4KHDHub releases carry DTS audio that many phones cannot decode; use an external player
  for those.

## Install

1. Download `MovieBox-Tui-android-<version>-arm64-v8a.apk` from the project's Releases page
   (`armeabi-v7a` for old 32-bit phones, `x86_64` for emulators/Chromebooks).
2. Open it on the phone and allow your browser or file manager to install unknown apps when
   Android asks.
3. Later versions install over it from **Settings → About → Check now** — never uninstall first.

Requires Android 8.0 (API 26) or newer.

## Documentation

| Page | Contents |
| --- | --- |
| [Architecture](architecture.md) | Modules, the Rust adapter, data ownership, shared-code changes |
| [Building](build.md) | Toolchain, debug/release builds, build properties |
| [Testing](testing.md) | Test suites, what is mocked and what is real, latest results |
| [Troubleshooting](troubleshooting.md) | Build, install, update, playback, FTP and BDIX problems |
| [Network Sources](network-sources.md) | Providers, BDIX, FTP servers and unified search |
| [BDIX and FTP](bdix-ftp.md) | BDIX detection, FTP/FTPS security, streaming and downloads |
| [Upstream Sync](upstream-sync.md) | How the port follows upstream changes |
| [Versioning](versioning.md) | Upstream, APK and API versions |
| [Data Migrations](migrations.md) | How user data survives updates |
| [Release Process](release-process.md) | Signing, release workflow, in-app updates |
| [Initial Audit](initial-audit.md) | The repository audit the port started from |
