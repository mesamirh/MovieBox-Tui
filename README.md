# MovieBox

MovieBox is a media browser and player with both a terminal interface and a
browser interface.

The browser fork includes catalog browsing, search, title details, release
selection, playback, watch history, resume controls, favorites, downloads,
add-ons, Live TV, and shared settings.

## MovieBox Web

![MovieBox Web home](docs/screenshots/home-current.png)

Run the web interface on Windows:

```powershell
.\run-web.ps1 -RebuildFrontend
```

Open `http://127.0.0.1:8787`.

The web build is password-free and intended for local use. The default
`127.0.0.1` binding should not be exposed to an untrusted network.

For requirements, manual builds, configuration, API routes, screenshots,
development, and troubleshooting, see [docs/web.md](docs/web.md).

## Features

- Browse Home, Movies, Series, and Anime catalogs.
- Search providers and open title details.
- Choose seasons, episodes, languages, and releases.
- Play MP4, HLS, and DASH sources.
- Resume unfinished playback.
- Track watch history and favorites.
- Download supported sources.
- Configure providers and Stremio add-ons.
- Browse M3U Live TV playlists.

## Frontend development

```powershell
cd web
npm install
npm run dev
```

The Vite development server uses `127.0.0.1:8787` for API requests. Start
`moviebox-web` separately.

Production frontend build:

```powershell
cd web
npm run build
```

## Backend development

```powershell
cargo build --no-default-features --bin moviebox-web
& .\target\debug\moviebox-web.exe
```

Set `MOVIEBOX_WEB_STATIC_DIR` to `web\dist` to serve the built browser UI.

## Terminal interface

The repository also contains the original terminal application. General TUI
usage and controls are available in the guides under [docs/](docs/).

```powershell
cargo run -- moviebox-tui
```

## Documentation

- [Web interface guide](docs/web.md)
- [Controls](docs/controls.md)
- [Configuration](docs/config.md)
- [Content providers](docs/providers.md)
- [Stremio add-ons](docs/addons-mode.md)
- [Live TV](docs/tv-mode.md)
- [Downloads](docs/downloads.md)
- [Media players](docs/players.md)

## License

MovieBox uses MIT/Apache-2.0 licensing. See [LICENSE-MIT](LICENSE-MIT) and
[LICENSE-APACHE](LICENSE-APACHE).

## Upstream

This fork is based on [mesamirh/MovieBox-TUI](https://github.com/mesamirh/MovieBox-TUI).
