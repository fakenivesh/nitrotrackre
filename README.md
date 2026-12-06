# Nitrotrackre

Nitrotrackre has platform-specific frontends under `ui/src/platform`:

- **Linux:** a Ratatui terminal library UI. Run it with `cargo run --manifest-path ui/Cargo.toml`.
- **Android:** an isolated entry point reserved for the native Android frontend.

The frontends share the Rust backend and its SQLite library database.

For the complete architecture, data model, Linux controls, cover-cache behavior, build instructions, and extension notes, see the [application guide](docs/APP_GUIDE.md).
