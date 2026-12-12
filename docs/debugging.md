# Debugging

The app writes a sanitized file log so full errors are available even though the TUI
only shows a short status line. See [logging.md](logging.md) for location and settings.

## Reproducing an issue

1. Run with debug logging:
   `MOVIEBOX_LOG=debug moviebox-tui`
2. Reproduce the problem (search, open details, play, download, TV).
3. Grab the current log file (path printed at startup, and in the log's session header):
   - macOS: `~/Library/Application Support/moviebox-tui/logs/moviebox-tui_rCURRENT.log`
   - Windows: `%LOCALAPPDATA%\moviebox-tui\logs\moviebox-tui_rCURRENT.log`
   - Linux: `$XDG_DATA_HOME/moviebox-tui/logs/moviebox-tui_rCURRENT.log`
     (else `~/.local/share/moviebox-tui/logs/moviebox-tui_rCURRENT.log`)
4. Include it when opening an issue.

## What to include in a GitHub issue

- The version (`moviebox-tui --version`).
- Operating system and terminal (e.g. macOS + iTerm2, Windows + Windows Terminal,
  Termux).
- The player used, if the issue is playback.
- The log file (sanitized and safe to share; URLs and paths are redacted).

## Reading the log

Each line is `[timestamp] LEVEL [module:line] message`. Focus on `ERROR` lines first;
`WARN` lines explain recoverable fallbacks (e.g. a 4KHD mirror rejected, subtitles
unavailable). With `MOVIEBOX_LOG=debug` you also get request context.

## Known quick checks

- "Player unavailable" -> no mpv/VLC/IINA detected; set `MOVIEBOX_PLAYER` or install one.
- "no playable mirrors" on 4KHD -> all mirrors were rejected by the preflight; the log lists each mirror and the reason.
- TV mode "no channels" -> playlists failed to load; the log names the failing source.

## Known limitations and platform quirks

- Loopback proxy routing: streams carrying auth headers (such as MovieBox signed cookies) route through the local detached HTTP proxy (`src/proxy.rs`) for `VLC`, `AndroidIntent`, and DASH `.mpd` playback.
- MovieBox signing: `src/providers/moviebox/crypto.rs` uses the mobile API's client-signing key and a generated device identity; treat that module as one unit.
- 4KHDHub mirror rotation: mirrors are scored and probed concurrently (`select_ok` in chunks of 3). If all mirrors on an older release are dead or expired, the resolver fails fast (<4.5s) so you can pick another release.
- Android / Termux intents: `am` / `termux-am` forward `User-Agent`, `Referer`, and subtitles (`subtitles_location`/`subs`), whereas chooser-based `termux-open` launches open the raw URL directly.
- Windows 11 Smart App Control (SAC): unsigned browser-downloaded binaries carry `ZoneId=3`. `install.ps1` clears this with `Unblock-File`; for manual ZIP downloads, unblock the binary in File Properties or run `Unblock-File moviebox-tui.exe`.
