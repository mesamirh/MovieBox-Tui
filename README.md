<div align="center">

# MovieBox-TUI

**Terminal interface to find, download, and stream movies, TV shows, and live TV using local media players.**

[English](README.md) | [বাংলা](README_BN.md) | [हिन्दी](README_HI.md) | [Español](README_ES.md)

[![CI](https://img.shields.io/github/actions/workflow/status/mesamirh/MovieBox-Tui/ci.yml?branch=main&label=CI&logo=github&style=flat)](https://github.com/mesamirh/MovieBox-Tui/actions/workflows/ci.yml)
[![crates.io](https://img.shields.io/crates/v/moviebox-tui.svg?logo=rust&style=flat)](https://crates.io/crates/moviebox-tui)
[![License](https://img.shields.io/badge/license-MIT%2FApache--2.0-blue.svg?style=flat)](#license--privacy)
[![Telegram](https://img.shields.io/badge/Telegram-Channel-2CA5E0?style=flat&logo=telegram&logoColor=white)](https://t.me/getfromme)
[![Sponsor](https://img.shields.io/badge/Sponsor-Support-EA4AAA?style=flat&logo=githubsponsors&logoColor=white)](docs/sponsors.md)
</div>

[moviebox-tui-walkthrough.webm](https://github.com/user-attachments/assets/7554a7e5-6ff5-49ec-9d87-f821ea99950e)

## Features

- Search and stream movies, TV series, anime, Asian dramas, Stremio addons, and M3U live TV playlists from one interface.
- Choose resolution (`4K`, `1080p`, `720p`, `480p`, `Auto`) and multi-language subtitles, then launch `mpv`, `VLC`, or `IINA` with auth headers and cookies forwarded.
- Download episodes or full seasons in parallel with HTTP range pause and resume.
- Navigate with Vim keys, mouse clicks, slash commands (`/help`, `/settings`), 10 built-in themes, and cover art in Kitty, Sixel, or iTerm2 terminals (with text fallback).

## Installation

### macOS & Linux

Homebrew (macOS):
```bash
brew tap mesamirh/moviebox-tui https://github.com/mesamirh/MovieBox-Tui
brew install moviebox-tui
```

> **Note:** If Homebrew prompts for tap verification on initial install, run `brew trust mesamirh/moviebox-tui`.

Install script (macOS & Linux):
```bash
curl -fsSL https://github.com/mesamirh/MovieBox-Tui/releases/latest/download/install.sh | bash
```

### Windows

Scoop:
```powershell
scoop bucket add moviebox https://github.com/mesamirh/MovieBox-Tui
scoop install moviebox-tui
```

PowerShell script:
```powershell
irm https://github.com/mesamirh/MovieBox-Tui/releases/latest/download/install.ps1 | iex
```

> **SmartScreen prompt:** If Windows displays *"Windows protected your PC"*, click **More info** → **Run anyway**.

### Android (Termux)
```bash
pkg update && pkg install -y curl tar openssl termux-tools termux-am
curl -fsSL https://github.com/mesamirh/MovieBox-Tui/releases/latest/download/install.sh | bash
termux-setup-storage
```

<details>
<summary><b>Cargo & Source Build</b></summary>

```bash
cargo install moviebox-tui --locked
```

From source:
```bash
git clone https://github.com/mesamirh/MovieBox-Tui.git
cd MovieBox-Tui
cargo build --release --locked
```

</details>

<details>
<summary><b>Verify Release Integrity</b></summary>

```bash
# 1. Checksum (catches corruption)
sha256sum -c SHA256SUMS --ignore-missing

# 2. Release signature over SHA256SUMS (Ed25519, release signing key)
cat > pubkey.pem <<'EOF'
-----BEGIN PUBLIC KEY-----
MCowBQYDK2VwAyEAlkMco1qVCU7q0MvdwoyourWFww2SSh2pFo6+IktBtfw=
-----END PUBLIC KEY-----
EOF
openssl enc -base64 -d -A -in SHA256SUMS.sig -out sig.raw
openssl pkeyutl -verify -rawin -pubin -inkey pubkey.pem -in SHA256SUMS -sigfile sig.raw

# 3. Build attestation
gh attestation verify <archive-file> -R mesamirh/MovieBox-Tui
```

</details>

<details>
<summary><b>Uninstall</b></summary>

```bash
moviebox-tui uninstall            # direct installs; add --purge to also delete config/data/cache
```

Or re-run the install command (`curl ... | bash` or `irm ... | iex`) and select Uninstall when prompted.

Package managers:
```bash
brew uninstall moviebox-tui     # Homebrew
scoop uninstall moviebox-tui    # Scoop
cargo uninstall moviebox-tui    # Cargo
```

</details>

### Requirements

- **Media player:** `mpv`, `VLC`, or `IINA` (macOS), or any external video player on Android.
- **DASH & downloads:** `yt-dlp` and `ffmpeg` for MovieBox DASH downloads (`yt-dlp` is also needed for DASH playback in IINA on macOS).
- **Posters (optional):** Sixel, Kitty, or iTerm2 support (Ghostty, Kitty, WezTerm, iTerm2, foot, Windows Terminal v1.22+).

## Quick Start

```bash
moviebox-tui
```

- Type to search, press `Enter` to open, then `Enter` again to play.
- Press `?` for shortcuts, type `/settings` for preferences, or run `moviebox-tui update` to update direct installs.

## Documentation

Full documentation at [**mesamirh.github.io/MovieBox-Tui**](https://mesamirh.github.io/MovieBox-Tui/) or [`docs/`](docs/):

| Guide | Description |
| :--- | :--- |
| [Keyboard & Controls](docs/controls.md) | Keybindings, vim navigation, and shortcuts |
| [Configuration](docs/config.md) | Settings, themes, and environment variables |
| [Content Providers](docs/providers.md) | Native scrapers (MovieBox, 4KHDHub, Dramachi, BDIX) |
| [Stremio Addons](docs/addons-mode.md) | Community addon configuration and streaming |
| [Media Players](docs/players.md) | Player detection, launch options, and flags |
| [Live TV & IPTV](docs/tv-mode.md) | M3U playlist import and channel streaming |
| [Downloads](docs/downloads.md) | HTTP range engine, pause, and resume |
| [Web interface](docs/web.md) | Browser UI setup, features, API, and screenshots |

## Web interface

MovieBox also includes a React browser interface backed by the native
`moviebox-web` server.

![MovieBox Web home](docs/screenshots/home-current.png)

```powershell
.\run-web.ps1 -RebuildFrontend
```

Open `http://127.0.0.1:8787`. The web build is password-free and intended for
local use. See [docs/web.md](docs/web.md) for manual builds, configuration,
development, API routes, troubleshooting, and screenshots.

## Sponsors & Contributing

- Interested in sponsoring MovieBox-TUI? See [sponsorship options and terms](docs/sponsors.md).
- Read [CONTRIBUTING.md](CONTRIBUTING.md) before opening a pull request, or report bugs via [GitHub Issues](https://github.com/mesamirh/MovieBox-Tui/issues).

## License & Privacy

Dual-licensed under [MIT](LICENSE-MIT) or [Apache-2.0](LICENSE-APACHE). MovieBox-TUI collects zero telemetry or analytics; history, favorites, and config stay local on disk.

## Disclaimer

MovieBox-TUI does not host or store media. It plays publicly available streams; users are responsible for complying with local laws.
