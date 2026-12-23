# MovieBox Web

MovieBox Web is a browser interface for the MovieBox TUI backend. It provides
catalog browsing, search, title details, playback, history, favorites,
downloads, add-ons, live TV, and shared application settings.

The web UI is a React/Vite single-page application in `web/`. The Rust
`moviebox-web` binary serves the API and, when configured, the built SPA.

## Screenshots

### Home

![MovieBox Web home](screenshots/home-current.png)

### Continue watching

![Continue watching](screenshots/continue-watching.png)

### Title details

![Title details and releases](screenshots/player-details.png)

### Player

![Fullscreen player](screenshots/player-fullscreen.png)

## Requirements

- Windows PowerShell
- Rust and Cargo
- Node.js and npm
- Optional: `yt-dlp` and `ffmpeg` for supported DASH downloads

## Quick start

From a source checkout or from a directory below the checkout:

```powershell
moviebox-tui web
```

The command builds the frontend and backend, starts the server, and opens
`http://127.0.0.1:8787`. If the installed binary cannot locate a source
checkout, set `MOVIEBOX_SOURCE_ROOT` to the repository root.

The repository runner remains available:

```powershell
.\run-web.ps1 -RebuildFrontend
```

Open `http://127.0.0.1:8787`.

If PowerShell blocks scripts:

```powershell
Set-ExecutionPolicy -Scope Process Bypass
.\run-web.ps1 -RebuildFrontend
```

Stop the server with `Ctrl+C`.

The current web build is password-free. Do not expose the default
`127.0.0.1` binding to an untrusted network.

## Manual build and run

Build the frontend:

```powershell
cd web
npm install
npm run build
cd ..
```

Build and start the backend:

```powershell
cargo build --no-default-features --bin moviebox-web

$env:MOVIEBOX_WEB_BIND = "127.0.0.1:8787"
$env:MOVIEBOX_WEB_STATIC_DIR = "$PWD\web\dist"
$env:MOVIEBOX_CONFIG_DIR = "$PWD\.local\config"
$env:MOVIEBOX_DATA_DIR = "$PWD\.local\data"
$env:MOVIEBOX_CACHE_DIR = "$PWD\.local\cache"

& .\target\debug\moviebox-web.exe
```

For a release build:

```powershell
cargo build --release --no-default-features --bin moviebox-web
& .\target\release\moviebox-web.exe
```

The runner script sets the local static/config/data/cache directories and
builds both parts unless a frontend build is already present.

## Configuration

| Variable | Default | Purpose |
| --- | --- | --- |
| `MOVIEBOX_WEB_BIND` | `127.0.0.1:8787` | HTTP listen address. |
| `MOVIEBOX_WEB_STATIC_DIR` | none | Directory containing the built SPA. |
| `MOVIEBOX_WEB_PUBLIC_URL` | none | Public URL used for deployment configuration. |
| `MOVIEBOX_CONFIG_DIR` | OS config directory | Config, history, favorites, add-ons, and TV playlists. |
| `MOVIEBOX_DATA_DIR` | OS data directory | Logs and downloads. |
| `MOVIEBOX_CACHE_DIR` | OS cache directory | Provider caches and posters. |

Environment variables set in one PowerShell process are not automatically
carried to later processes. Set them again for each manual server start.

## Features

- Browse Home, Movies, Series, and Anime catalogs.
- Search providers and use title suggestions.
- Open title details and choose season, episode, language/dub, and release.
- Play MP4, HLS, and DASH sources through server-issued playback tickets.
- Resume unfinished playback from Continue Watching and title details.
- Add titles to favorites and review watch history.
- Download direct sources or supported DASH sources.
- Import M3U playlists and browse Live TV.
- Configure providers and add-ons.

## Playback and resume

The player saves playback progress periodically and when the page or tab is
hidden. Continue Watching includes unfinished entries. Opening a title shows
Resume when matching unfinished history exists.

The player supports:

- Play/pause
- Seek and buffered progress
- Skip controls
- Volume and mute
- Playback speed
- Subtitles when provided
- Picture-in-picture where supported
- Fullscreen

Browser codec support differs by platform. `DASH/HEVC` streams can play only
when the browser and operating system support the required codec. If a HEVC
stream has no picture or has decoding corruption, try another browser or
release.

## API overview

| Method | Route | Purpose |
| --- | --- | --- |
| GET | `/api/health` | Server health |
| GET | `/api/home` | Catalog browse |
| GET | `/api/search` | Provider search |
| GET | `/api/suggest` | Search suggestions |
| GET | `/api/details` | Title details |
| GET | `/api/streams` | Available releases |
| POST | `/api/play` | Resolve a release into a playback ticket |
| GET/HEAD | `/api/stream/{ticket}/{*path}` | Stream proxy |
| GET | `/api/history` | Watch history |
| PUT | `/api/history/progress` | Update playback progress |
| DELETE | `/api/history` | Delete one history entry |
| DELETE | `/api/history/all` | Clear watch history |
| GET/POST/DELETE | `/api/favorites` | Favorites |
| GET/POST | `/api/downloads` | Download jobs |
| GET/PUT | `/api/tv/playlists` | Live TV playlists |
| GET | `/api/tv/channels` | Live TV channels |

API routes are local application routes; stream URLs returned to the browser
are handled through server-issued tickets.

## Troubleshooting

### Port 8787 is already in use

Stop the existing server or choose another bind address:

```powershell
$env:MOVIEBOX_WEB_BIND = "127.0.0.1:8788"
.\target\debug\moviebox-web.exe
```

When changing the bind port, update `run-web.ps1 -Bind` accordingly:

```powershell
.\run-web.ps1 -Bind "127.0.0.1:8788"
```

### Frontend changes are not shown

Rebuild and restart:

```powershell
cd web
npm run build
cd ..
.\run-web.ps1
```

If the server is already running, stop it with `Ctrl+C` before restarting.

### Search box is invisible or unstyled

Confirm `web/dist` was rebuilt after frontend changes and that
`MOVIEBOX_WEB_STATIC_DIR` points to `web\dist`.

### Video is black or decoding is corrupted

- Try another release or provider.
- Try a browser with HEVC/DASH support.
- Check the browser console and server logs.
- Update graphics/browser codecs and hardware acceleration settings.
- Direct MP4/HLS releases are the quickest fallback.

## Development

Frontend:

```powershell
cd web
npm install
npm run dev
```

The Vite dev server expects the API at `127.0.0.1:8787`. Start
`moviebox-web` separately, then open the Vite URL shown in the terminal.

Frontend production build:

```powershell
cd web
npm run build
```
