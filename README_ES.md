> Note: Translations may lag behind the English README.

<div align="center">

# MovieBox-TUI

**Interfaz de terminal para buscar, descargar y transmitir películas, series y TV en vivo mediante reproductores locales.**

[ English ](README.md) • [ বাংলা ](README_BN.md) • [ हिन्दी ](README_HI.md) • [ Español ](README_ES.md)

[![CI](https://img.shields.io/github/actions/workflow/status/mesamirh/MovieBox-Tui/ci.yml?branch=main&label=CI&logo=github&style=flat)](https://github.com/mesamirh/MovieBox-Tui/actions/workflows/ci.yml)
[![crates.io](https://img.shields.io/crates/v/moviebox-tui.svg?logo=rust&style=flat)](https://crates.io/crates/moviebox-tui)
[![License](https://img.shields.io/badge/license-MIT%2FApache--2.0-blue.svg?style=flat)](#licencia)
[![Telegram](https://img.shields.io/badge/Telegram-Channel-2CA5E0?style=flat&logo=telegram&logoColor=white)](https://t.me/getfromme)
</div>

[moviebox-tui-walkthrough.webm](https://github.com/user-attachments/assets/7554a7e5-6ff5-49ec-9d87-f821ea99950e)

## Características

- Reproduce películas, series, anime, dramas asiáticos y complementos comunitarios de Stremio en múltiples proveedores nativos.
- Importa listas M3U para TV en vivo con categorías de canales y búsqueda.
- Elige la calidad del stream (`4K`, `1080p`, `720p`, `480p`, `Auto`) antes de reproducir.
- Inicia directamente en `mpv`, `VLC` o `IINA` con reenvío de cabeceras de autenticación y cookies.
- Descarga episodios y temporadas completas en paralelo con pausa y reanudación por rangos HTTP.
- Selecciona pistas de subtítulos en múltiples idiomas antes de reproducir o descargar.
- Navega con atajos Vim, ratón, paleta de comandos (`/help`, `/settings`) y 9 temas integrados.
- Renderiza carátulas de forma nativa en Kitty, Sixel e iTerm2 con alternativa automática en texto.
- Guarda marcas de tiempo, historial y favoritos localmente en disco, sin telemetría.

## Requisitos previos

- Reproductor multimedia: `mpv`, `VLC` o `IINA` (macOS) / cualquier reproductor de video externo (Android).
- Pósters: terminal con soporte Sixel, Kitty o iTerm2 (Ghostty, Kitty, WezTerm, iTerm2, foot, Windows Terminal v1.22+).
- Reproducción DASH (IINA) y descargas: `yt-dlp` y `ffmpeg` (requeridos para descargas DASH de MovieBox, y `yt-dlp` es requerido para reproducir DASH en IINA en macOS).

## Instalación
macOS / Linux / Termux:
```bash
curl -fsSL https://github.com/mesamirh/MovieBox-Tui/releases/latest/download/install.sh | bash
```

Windows (PowerShell):
```powershell
irm https://github.com/mesamirh/MovieBox-Tui/releases/latest/download/install.ps1 | iex
```

Homebrew, Scoop, Cargo, verificación y desinstalación: ver [docs/installation.md](docs/installation.md).

## Inicio rápido

```bash
moviebox-tui
```

- Escribe cualquier título para buscar, presiona `Enter` para reproducir.
- Presiona `?` dentro de la interfaz para ver los atajos, o escribe `/settings` para abrir las preferencias.

## Documentación

Las guías completas y referencias de arquitectura están disponibles en [**mesamirh.github.io/MovieBox-Tui**](https://mesamirh.github.io/MovieBox-Tui/) o en el directorio [`docs/`](docs/):

| Guía | Descripción |
| :--- | :--- |
| [Teclado y Controles](docs/controls.md) | Atajos de teclado, navegación vim, búsqueda y comandos |
| [Configuración](docs/config.md) | Opciones de configuración, personalización de temas y variables de entorno |
| [Proveedores de Contenido](docs/providers.md) | Scrapers nativos (MovieBox, 4KHDHub, Dramachi, BDIX) |
| [Complementos de Stremio](docs/addons-mode.md) | Instalación de addons comunitarios, URLs de manifiestos y resolución de streams |
| [Reproductores Multimedia](docs/players.md) | Detección de reproductores, opciones de inicio y aceleración por hardware |
| [TV en vivo e IPTV](docs/tv-mode.md) | Importación de listas M3U, búsqueda de canales y streaming en vivo |
| [Descargas por Lotes](docs/downloads.md) | Descargas multisegmento por rangos HTTP con soporte de pausa y reanudación |

## Patrocinadores

¿Te interesa patrocinar MovieBox-TUI? Consulta las [opciones y términos de patrocinio](https://github.com/mesamirh/MovieBox-Tui/blob/main/docs/sponsors.md).

## Contribuir

Cualquier contribución es bienvenida. Revisa [CONTRIBUTING.md](CONTRIBUTING.md) antes de enviar pull requests.

Reporta errores o sugiere nuevas funciones a través de [GitHub Issues](https://github.com/mesamirh/MovieBox-Tui/issues).

## Privacidad

MovieBox-TUI contiene cero telemetría, análisis o seguimiento de usuarios. Todo el historial de búsqueda, marcadores y archivos de configuración permanecen estrictamente en tu sistema de archivos local.

## Licencia

Distribuido bajo licencias [MIT](LICENSE-MIT) o [Apache-2.0](LICENSE-APACHE).

## Descargo de responsabilidad

Este proyecto no aloja ni almacena ningún contenido multimedia. Es un cliente independiente para reproducir transmisiones de video disponibles públicamente. Los usuarios son responsables de cumplir con las leyes de sus respectivos países.
