# Cross-Platform Support

MovieBox-TUI runs on **macOS**, **Linux**, **Windows**, and **Android (Termux)**.

## Supported Operating Systems

### macOS
- Media players: `IINA` (CLI + app bundle), `mpv`, and `VLC`. (Note: `yt-dlp` must be in `PATH` for DASH `.mpd` playback in `IINA`.)
- Binaries: shipped as universal binaries supporting both Apple Silicon (`arm64`) and Intel (`x86_64`).

### Linux
- Media players: native `mpv`, `VLC`, or Flatpaks (`flatpak run --file-forwarding --filesystem=xdg-cache/moviebox-tui:ro --filesystem=xdg-data/moviebox-tui --filesystem=/tmp:ro <app-id>`).
- Binaries: static Musl executables compatible with glibc and musl systems across x86_64 and aarch64.

### Windows
- Media players: discovers `mpv.exe` and `vlc.exe` via WinGet, Scoop, Program Files, and the Windows Registry.
- Process safety: processes launch with `CREATE_NO_WINDOW` and independent process groups so terminal signals do not terminate playback or downloads.
- Path compatibility: supports Windows drive letters (`C:\...`), backslashes (`\`), forward slashes (`/`), and UNC paths.

### Android (Termux)
- Media players: uses Android intent dispatchers (`termux-open` / `am start`) to stream directly to external video players (VLC for Android, Just Player, MX Player, MPV Android) in headless CLI environments.
- Graphical desktops (Termux:X11, uDroid, PRoot): when an active `$DISPLAY` or `$WAYLAND_DISPLAY` is present, native desktop players (`mpv`, `VLC`) take priority over Android intent dispatchers.
- Prerequisites: run `pkg install -y termux-tools` in Termux.
- Subtitles: saved to shared storage (`~/storage/downloads/moviebox_subs`) or served over the local `StreamRelay` loopback HTTP proxy when Termux shared storage is not mounted.
- DNS: built-in DNS resolver queries public resolvers (Cloudflare, Google, Quad9) without requiring root or Android JNI.
## Terminal Compatibility

MovieBox-TUI adapts to your terminal emulator:

- Images & posters: detects Kitty graphics, Sixel, and iTerm2 protocols (Ghostty, Kitty, WezTerm, iTerm2, foot, Alacritty, and Windows Terminal v1.22+). In Windows Terminal v1.22+, enable Sixel under Settings -> Profiles -> Defaults -> Advanced -> Enable Sixel graphics (or `"experimental.sixelSupport": true` in `settings.json`). Terminals without image support display text containers (`No Art`). Disable with `MOVIEBOX_NO_IMAGE=1` or force with `MOVIEBOX_IMAGE_PROTOCOL=sixel`.
- Colors & themes: detects 24-bit TrueColor, 256-color palettes, and high-contrast monochrome mode (`NO_COLOR=1`).
- Keyboard navigation: uses the Kitty keyboard protocol on supported emulators. Mobile Termux keyboards use standard ANSI input to avoid character garbage.
- Window titles: updates terminal window titles based on the current title and screen mode.
