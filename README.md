# Nitrotrackre

Nitrotrackre is a personal tracker and media launcher for anime, manga, novels, movies, and games with platform-specific frontends under `ui/src/platform`:

- **Linux:** a Ratatui/Crossterm terminal UI with Kitty graphics support (`kitten icat` covers and an in-TUI manga/manhwa reader). Run it with `cargo run --manifest-path ui/Cargo.toml`.
- **Android:** an isolated entry point reserved for the native Android frontend.

The frontends share the Rust `backend` crate and an XDG-backed SQLite database (`$NITROTRACK_DB`, `$XDG_DATA_HOME/nitrotrack/database.db`, or `~/.local/share/nitrotrack/database.db`).

## Key Features

- **Themed TUI & Dashboard:** 8 curated color palettes (`Tokyo Night`, `Catppuccin Mocha`, `Gruvbox Dark`, `Nord`, `Dracula`, `Rosé Pine`, `Kanagawa`, `Everforest`) that automatically rotate on every launch (persisted via `last_theme_index`), with `\` to cycle live and `?` for the keybinding help overlay. Includes stat cards, a completion progress gauge, interactive `Continue` list (`Enter` to jump, `w` to launch), and background activity spinner.
- **Media catalog & personal library:** Live search-as-you-type (`/`), pre-filled edit prompts (`p`, `t`, `v`, `n`, `b`, `m`, `e`), fast navigation (`g`/`G`/`Home`/`End`/`PageUp`/`PageDown`/`Ctrl+u`/`Ctrl+d`), clipboard copy (`y`/`Y`), and browser launch (`B`).
- **AniList sync:** Import a public AniList user list with `I`, authorize with `A` + `T`, and push local updates in the background with `U` (dirty tracking + rate-limit handling). See the [AniList section of the application guide](docs/APP_GUIDE.md#anilist-import-and-push).
- **Seanime extensions (`E` / `w`):** Run `onlinestream-provider`, `manga-provider`, and `anime-torrent-provider` Seanime extensions in an embedded QuickJS + TypeScript (`oxc`) sandbox:
  - Play anime streams in `mpv` with provider headers and subtitles.
  - Read manga/manhwa inside the TUI using Kitty's Graphics Protocol, with auto-detected continuous vertical strip scrolling, automatic next-chapter background downloading, session reading-position memory, and chapter cache management (`d` / `D` / `x`).
  - Search and open anime torrent magnet links via `xdg-open` and clipboard helpers.

## Docs

- [Application guide](docs/APP_GUIDE.md) — architecture, database schema, controls, AniList sync, Seanime extensions, and manga reader details.
- [UI guide](ui/README.md) — Linux TUI controls, cover previews, and reader shortcuts.
- [Seanime extensions architecture](docs/SEANIME_EXTENSIONS_PLAN.md) — runtime, host globals, provider contracts, and storage layout.
