# Cross-Platform Support

MovieBox-TUI runs on macOS, Linux, Windows, and Android (Termux).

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
- Background proxy: disable battery optimization for Termux (or keep `termux-wake-lock` active) so Android does not freeze the local `StreamRelay` proxy while an external video player is in the foreground.
- DNS: built-in DNS resolver queries public resolvers (Cloudflare, Google, Quad9) without requiring root or Android JNI.

## Terminal Compatibility

MovieBox-TUI adapts to your terminal emulator:

- Images & posters: detects Kitty graphics, Sixel, and iTerm2 protocols (Ghostty, Kitty, WezTerm, iTerm2, foot, Alacritty, and Windows Terminal v1.22+). In Windows Terminal v1.22+, enable Sixel under Settings -> Profiles -> Defaults -> Advanced -> Enable Sixel graphics (or `"experimental.sixelSupport": true` in `settings.json`). Terminals without image support display text containers (`No Art`). Disable with `MOVIEBOX_NO_IMAGE=1` or force with `MOVIEBOX_IMAGE_PROTOCOL=sixel`.
- Colors & themes: detects 24-bit TrueColor, 256-color palettes, and high-contrast monochrome mode (`NO_COLOR=1`).
- Keyboard navigation: uses the Kitty keyboard protocol on supported emulators. Mobile Termux keyboards use standard ANSI input to avoid character garbage.
- Window titles: updates terminal window titles based on the current title and screen mode.

## Platform notes

- **Prebuilt targets.** Releases ship for Linux (`x86_64`, `aarch64`, `armv7` musl), macOS (`arm64`, `x86_64`, and Universal), Windows (`x64`, `arm64`), and Android (`arm64`). Other architectures and BSDs build from source.
- **Windows long paths.** Deeply nested download or cache paths can hit the 260-character limit. Either keep your download folder shallow or enable long paths via Group Policy ("Enable Win32 long paths") or the `LongPathsEnabled` registry value under `HKLM\SYSTEM\CurrentControlSet\Control\FileSystem`.
- **Custom player paths on Windows.** Include the `.exe` extension (`mpv.exe`, not `mpv`). Auto-detection checks WinGet, Scoop, Program Files, and the Windows registry for `mpv.exe` and `vlc.exe` instead of relying on `PATHEXT`.
- **SmartScreen and antivirus warnings.** Release binaries are not signed with an OV/EV code-signing certificate, so SmartScreen or Windows Defender may flag a new download. Check the file's SHA-256 against `SHA256SUMS` (whose signature the installer verifies) before restoring it, and do not disable antivirus globally.
- **Terminal capabilities.** Inside `tmux` or `screen`, the app skips graphics protocol probes because multiplexers mangle the responses, so posters fall back to halfblocks/text unless `MOVIEBOX_IMAGE_PROTOCOL` is set. On Windows, the app expects VT processing (Windows Terminal or a modern `conhost`); older `conhost` builds show raw escape sequences. BSDs are build-from-source only with no prebuilt binaries or CI checks.
