# Nitrotrackre

Nitrotrackre is a personal tracker and media launcher for anime, manga, novels, movies, and games with platform-specific frontends under `ui/src/platform`:

- **Linux:** a Ratatui/Crossterm terminal UI with Kitty graphics support (`kitten icat` covers and an in-TUI manga/manhwa reader). Run it with `cargo run --manifest-path ui/Cargo.toml`.
- **Android:** an isolated entry point reserved for the native Android frontend.

The frontends share the Rust `backend` crate and an XDG-backed SQLite database (`$NITROTRACK_DB`, `$XDG_DATA_HOME/nitrotrack/database.db`, or `~/.local/share/nitrotrack/database.db`).

## Key Features

- **Media catalog & personal library:** Track status, progress, totals, scores, dates, favorites, and notes across anime, manga, novels, movies, and games.
- **AniList sync:** Import a public AniList user list with `I`, authorize with `A` + `T`, and push local updates in the background with `U` (dirty tracking + rate-limit handling). See the [AniList section of the application guide](docs/APP_GUIDE.md#anilist-import-and-push).
- **Seanime extensions (`E` / `w`):** Run `onlinestream-provider`, `manga-provider`, and `anime-torrent-provider` Seanime extensions in an embedded QuickJS + TypeScript (`oxc`) sandbox:
  - Play anime streams in `mpv` with provider headers and subtitles.
  - Read manga/manhwa inside the TUI using Kitty's Graphics Protocol, with auto-detected continuous vertical strip scrolling, automatic next-chapter background downloading, and chapter cache management (`d` / `D` / `x`).
  - Search and open anime torrent magnet links via `xdg-open` and clipboard helpers.

## Docs

- [Application guide](docs/APP_GUIDE.md) — architecture, database schema, controls, AniList sync, Seanime extensions, and manga reader details.
- [UI guide](ui/README.md) — Linux TUI controls, cover previews, and reader shortcuts.
- [Seanime extensions architecture](docs/SEANIME_EXTENSIONS_PLAN.md) — runtime, host globals, provider contracts, and storage layout.
