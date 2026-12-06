# Nitrotrackre: application guide

This guide describes the application as it exists in this repository. It covers the workspace, startup flow, Linux terminal interface, shared Rust backend, SQLite data model, cover-image cache, build commands, and current platform limits. It is intended both for someone using the app and for someone extending its code.

## 1. What the application does

Nitrotrackre is a personal tracker for anime, manga, novels, movies, and games. Its data is divided into two related concepts:

- **Media catalog:** records describing titles and their shared metadata, such as type, title, description, release year, and cover reference.
- **Personal library:** the subset of catalog media the user tracks, with status, progress, score, dates, favorite flag, and notes.

The current usable frontend is a Linux terminal user interface. It displays a dashboard and an All/catalog view, with tabs that filter the catalog to one media type. The UI is written in Rust using Ratatui and Crossterm. The backend is a sibling Rust crate that owns SQLite access and the shared cover cache API.

Android has a platform-specific module and is selected at compile time, but that module is currently only a placeholder: it prints that the Android frontend is not implemented. The backend API is shared by both targets in the crate architecture; the current Android placeholder does not yet call it or provide an image view.

## 2. Repository layout

```text
.
├── backend/
│   ├── Cargo.toml
│   └── src/
│       ├── lib.rs                   Backend facade and initialization
│       ├── image_cache.rs           Persistent remote cover cache
│       └── database/
│           ├── mod.rs               Models and database operations
│           └── helper/
│               └── init.rs          SQLite connection and schema
├── ui/
│   ├── Cargo.toml
│   └── src/
│       ├── main.rs                  Compile-time platform selection
│       └── platform/
│           ├── linux.rs             Ratatui terminal application
│           └── android.rs           Android placeholder entry point
├── docs/
│   └── APP_GUIDE.md                 This guide
└── README.md
```

`backend` is a Rust library crate. `ui` is the executable crate and depends on `backend` through a local path dependency. The UI chooses exactly one platform module using `cfg(target_os = ...)`; unsupported operating systems trigger a compile error in `ui/src/main.rs`.

## 3. Build and run

Run from the repository root:

```sh
cargo run --manifest-path ui/Cargo.toml
```

Equivalent from `ui/`:

```sh
cargo run
```

Build/check the UI crate and its backend dependency:

```sh
cargo check --manifest-path ui/Cargo.toml
```

The Linux frontend uses Ratatui/Crossterm and embeds the backend as a library; there is no separate backend daemon or network service. The backend opens SQLite in-process. A database named `database.db` is opened relative to the process's current working directory, so launching the binary from different directories can select different database files. The repository includes `ui/database.db`, but the initialization code itself uses the relative filename rather than resolving that file from the executable path.

For the image preview, the Linux UI invokes Kitty's `kitten icat` command. A terminal that supports Kitty's graphics protocol and a compatible `kitten` executable are needed to see rendered covers. Cover downloading currently invokes `curl`.

## 4. Startup and platform selection

`ui/src/main.rs` declares `platform::run()` from one of two source files:

- Linux builds include `platform/linux.rs`.
- Android builds include `platform/android.rs`.
- Other targets are rejected at compile time.

On Linux, `run()` enables raw terminal mode, enters the alternate screen, constructs a Ratatui terminal, and enters the application loop. The loop initializes the backend, refreshes the current view, polls finished cover-download tasks, draws the TUI, renders the selected cover, and waits briefly for keyboard input. On exit it clears the Kitty image, disables raw mode, leaves the alternate screen, and restores the cursor.

On Android, `run()` currently prints a message and returns successfully. There is not yet a native Android screen, lifecycle integration, storage policy, or image-rendering component.

## 5. Backend architecture

`backend::init()` builds a `Backend` containing:

- `database::Database`: the SQLite API used by the frontends.
- `image_cache::ImageCache`: a stateless handle to the shared cover cache implementation.

The database and image cache are separate services. Cover URLs are stored as strings in media rows; downloading a URL is a cache operation initiated by the UI when it needs an image. Local cover paths are also accepted by the Linux UI and are opened directly by Kitty.

### Database initialization

`Database::init()` calls `helper::init::init_database()`. Initialization:

1. Opens `database.db` relative to the current directory.
2. Enables SQLite foreign-key enforcement.
3. Runs `CREATE TABLE IF NOT EXISTS` statements for the schema.

Initialization failures panic rather than being returned to the caller. There is no separate migration framework in the current code. The schema creation statements create missing tables but do not alter old table definitions.

### Main database model

The schema has a common `media` table, optional type-specific detail tables, and a `library` table:

| Table | Purpose | Important fields and rules |
| --- | --- | --- |
| `media` | Catalog item common fields | `id`, constrained `type`, required `title`, optional `description`, `release_year`, `cover_url` |
| `anime` | Anime metadata | `media_id` primary/foreign key, `total_episodes`, `episode_duration`, `season`, optional `anilist_url` |
| `manga` | Manga metadata | `media_id` primary/foreign key, `total_chapters`, `total_volumes`, `publication_status`, optional `anilist_url` |
| `novel` | Novel metadata | `media_id` primary/foreign key, `novel_format`, `total_chapters`, `total_volumes`, `total_pages` |
| `game` | Game metadata | `media_id` primary/foreign key, `developer`, `platform`, `game_mode` |
| `library` | A user's tracking entry for catalog media | status, score, progress and unit, total, dates, favorite, notes, `updated_at` |

The allowed media types are `anime`, `manga`, `novel`, `movie`, and `game`. Movie has no dedicated detail table. Type-specific rows use `media_id` as a primary key, so each media item can have at most one row in its matching detail table. Their foreign keys cascade on deletion of the media record.

The library has a unique `media_id`, so one media record can appear in the collection at most once. Deleting a media row also deletes its library row. Removing a library entry does not delete its media catalog record. `clear_library()` removes all collection entries while leaving catalog media intact.

Library statuses are constrained to `planned`, `in_progress`, `completed`, `on_hold`, and `dropped`. Score is either null or between 0 and 10. Progress is a floating point number defaulting to zero; the database schema does not constrain it to be nonnegative, though the update helpers clamp ordinary progress updates/increments/decrements at zero. `updated_at` defaults to the SQLite current timestamp and most library mutations refresh it.

### Database API overview

`backend/src/database/mod.rs` exposes the following groups of methods:

- **Media catalog:** add/update/delete media, existence checks, fetch by ID, list by type, and title search.
- **Type details:** add/update/get/delete anime, manga, novel, and game detail rows.
- **Library membership:** add/remove entries, membership check, clear collection, list collection, fetch an entry.
- **Tracking fields:** status, score, favorite, notes, dates, current progress, total progress, reset, mark complete, and mark planned.
- **Queries:** search, filter, sort, dashboard statistics, recently updated entries, in-progress entries, favorites, and a random library item.

Most SQL methods return `rusqlite::Result`. Mutation methods commonly return `bool` to report whether a row was affected. This lets the UI distinguish a successful update from an ID that no longer exists. Adding duplicate library membership or violating schema constraints is surfaced as a SQLite error.

`LibraryItem` is the joined presentation model returned for collection records. It includes both the library row ID and media row ID, media type/title, status and tracking fields. Its `percentage` is calculated as `progress * 100 / total_progress`, rounded to one decimal, only when total progress is greater than zero; otherwise it is `None`.

`Statistics` contains total collection count, completed count, in-progress count, favorite count, and average score. The dashboard additionally queries per-type and per-status counts, recent entries, and in-progress entries.

## 6. Linux terminal UI

### Screen layout

The Linux UI has seven tabs:

1. Dashboard
2. All media
3. Anime
4. Manga
5. Novel
6. Movie
7. Game

The Dashboard summarizes the user's collection: total entries, completed and in-progress counts, favorites, average score, counts by type and status, recently updated items, and items to continue. Pressing `g` on the dashboard selects a random item from the collection and displays its title in the status message.

The All/type views show catalog rows. A row displays title, type, collection status (or `Available`), progress, score, and favorite marker. The side panel shows release year, description, type-specific metadata when available, and collection-specific fields when the item is in the library. A cover preview is drawn in the lower part of the side panel when a cover is set.

The UI refreshes catalog and collection data repeatedly while the loop runs. When a type, search, or collection filter is active, the current selection is kept within the available row range.

### Keyboard controls

Keys are handled by `handle_key()` in `ui/src/platform/linux.rs`. When a prompt is open, the UI accepts typed characters, Backspace, Enter, and Escape; other navigation keys do not operate the underlying view.

| Key | Where | Action |
| --- | --- | --- |
| `1`…`7` | Anywhere | Switch to Dashboard, All, Anime, Manga, Novel, Movie, Game |
| `Tab` | Anywhere | Advance to the next tab, wrapping back to Dashboard |
| `q`, `Esc` | No prompt | Exit the application |
| `Esc` | Prompt open | Cancel the prompt |
| `j` / Down | Catalog | Move selection down |
| `k` / Up | Catalog | Move selection up |
| `/` | Anywhere | Open title search prompt |
| `a` | Catalog | Add media through type, title, and year prompts |
| `I` | Anywhere | Import a public AniList user's anime and manga list by username |
| `c` | Catalog | Add selected media to the collection if not already present |
| `d` | Catalog | Remove selected item from the collection; retain catalog record |
| `D` | Catalog | Delete selected media record (its foreign-key dependents cascade) |
| `e` | Catalog | Rename selected media |
| `m` | Catalog | Add or edit type-specific metadata |
| `z` | Catalog | Delete selected type-specific metadata row |
| `u` | Catalog | Set or replace selected item's cover reference |
| `x` | Catalog | Cycle the type filter: all, anime, manga, novel, movie, game, all |
| `h` | Catalog | Cycle the status filter through the five statuses and back to none |
| `l` | Catalog | Cycle membership filter: all, in collection, available, all |
| `F` | Catalog | Toggle favorites-only filtering |
| `o` | Catalog | Cycle sort: recently updated, title, score, progress, release year |
| `O` | Catalog | Toggle ascending/descending order |
| `0` | Catalog | Clear search and all catalog filters/sort settings |
| `f` | Catalog collection item | Toggle favorite |
| `s` | Catalog collection item | Cycle status through planned, in progress, on hold, dropped, planned |
| `C` | Catalog collection item | Mark completed and set finish date to today |
| `P` | Catalog collection item | Mark as planned |
| `+` / `=` | Catalog collection item | Increase progress by one |
| `-` | Catalog collection item | Decrease progress by one, clamped to zero |
| `p` | Catalog collection item | Set current progress |
| `t` | Catalog collection item | Set/clear total progress |
| `r` | Catalog collection item | Reset current progress and clear its total/unit |
| `v` | Catalog collection item | Set score or clear it with empty input |
| `n` | Catalog collection item | Set notes or clear them with empty input |
| `b` | Catalog collection item | Set start and finish dates |
| `X` | Anywhere | Open collection clear confirmation; must type `CLEAR` |

“Catalog collection item” means a selected catalog entry that also has a library row. Collection editing keys will report that a collection item must be selected when the current media is not in the collection. The membership, favorites, search, and sorting filters can be combined. Cycling the type (`x`) or status (`h`) filter clears the current search text in the implementation. `0` resets the view to unfiltered media and the default sort.

### Add-media workflow

Adding media is a sequence of prompts:

1. Choose a media type from the allowed set.
2. Enter a non-empty title.
3. Enter a release year or leave it empty.
4. The UI inserts the common `media` row and, for anime/manga/novel/game, an empty detail row.
5. The UI adds the new media to the personal collection.
6. If collection insertion succeeds, a cover prompt opens.

If media creation succeeds but adding the library row fails, the media row remains saved and the UI reports that the collection step failed. An empty cover prompt keeps the existing cover (for a new item, no cover remains set).

### Metadata input formats

The `m` prompt parses comma-separated values. Empty fields are stored as null. Numeric fields must parse to their indicated type.

| Type | Input order | Example |
| --- | --- | --- |
| Anime | episodes, episode duration in minutes, season, AniList URL | `12,24,Spring 2025,https://anilist.co/anime/1` |
| Manga | chapters, volumes, publication status, AniList URL | `85.5,9,ongoing,https://anilist.co/manga/1` |
| Novel | format, chapters, volumes, pages | `light novel,120,8,2400` |
| Game | developer, platform, mode | `Studio,PC,Single-player` |

The AniList import (`I`) fetches the public anime and manga lists for the entered username. It matches existing catalog entries by AniList URL first and exact title second, then creates missing items. Repeated imports refresh status, progress, total when available, score, release year, and cover from AniList. The import uses `curl` and requires an internet connection. AniList progress and scores map to the app's episode/chapter progress and 0–10 score fields.

Movie currently has no additional metadata fields, so the UI reports that there are no details for that type.

### Progress, score, and date behavior

Progress and totals are represented as floating point numbers so partial chapters or other non-integer units can be tracked. The UI progress prompt updates the current value while preserving the existing total and unit. The UI currently does not provide a prompt to change the progress unit; it is retained when progress is edited and cleared by reset. Total progress can be emptied to clear it. The database's completion percentage is only defined when total progress is positive.

Scores are accepted by SQLite only when in the range 0–10. The UI parses a number and relies on the database constraint to reject out-of-range values. Empty score input clears the score. Dates are stored as text; the UI expects `start,finish` in `YYYY-MM-DD` form, but the database layer does not validate the date format. Empty date components clear those fields.

Marking an item complete sets status to `completed`, copies total progress into current progress when a total exists, sets `finish_date` to today's SQLite date, and updates `updated_at`. Marking planned only changes the status and update timestamp.

## 7. Cover references and image cache

The `media.cover_url` column can hold either a local path or an HTTP/HTTPS URL. The database stores the entered string and does not copy a local image. The Linux renderer interprets HTTP and HTTPS prefixes as remote covers; other values are treated as filesystem paths.

### Cache path rules

`backend::image_cache::ImageCache::path_for(url)` creates the cache directory and returns the deterministic path for the URL:

1. Use `$XDG_CACHE_HOME` if set.
2. Otherwise use `$HOME/.cache` if `HOME` is set.
3. Otherwise use the system temporary directory.
4. Append `nitrotrack/covers`.
5. Compute a stable 64-bit FNV-1a hash over the complete URL and use it as the filename.
6. Derive a short alphanumeric extension (up to eight characters) from the URL path, or use `.img` when no acceptable extension exists.

Query and fragment data are excluded when choosing the extension, but remain part of the URL hash. Consequently, different query variants get different cache entries even if their path extensions match.

`ImageCache::get_or_fetch(url)` returns the existing regular file when present. Otherwise, it invokes `curl` with redirect following, failure-on-HTTP-error, and a 30-second maximum duration. Curl writes to a uniquely named temporary sibling file. On success, the backend renames the temporary file to the final cache path so incomplete downloads are not published as completed cache entries. If another concurrent fetch has already created the destination, that completed file is used. Failed downloads remove their temporary file and return an I/O error.

### Linux display lifecycle

The Linux UI only asks the backend for a cache path when the selected item has an HTTP/HTTPS cover. If that path does not exist, it starts one background thread for that URL and returns to the main event loop immediately. The UI tracks pending and failed URLs to avoid repeatedly starting the same request or showing the same failure every render frame. When a download finishes, the UI consumes the result, updates its status message, and the next render can pass the cached file to `kitten icat`.

The UI draws a successfully cached/local image with Kitty's image protocol, sized to the cover region in the right-hand panel. When selection changes or the view no longer displays a selected item, it clears the prior Kitty image. A render error is remembered for that URL during the current process and shown in the status line.

### Cache limitations

- The cache has no eviction, expiry, size limit, or manual clear command.
- The cache key is a 64-bit non-cryptographic hash; it is intended for stable naming, not security or collision resistance guarantees.
- URL validation is not performed by `ImageCache`; callers are expected to pass an image URL.
- The backend download implementation requires `curl` to be installed and available in `PATH`.
- The cache path follows desktop environment variables. Android may need a platform-specific cache directory and download transport before this service is suitable for an installed Android app.
- A local path is never copied into this cache.

## 8. Error handling and persistence notes

Database query/update errors generally appear as text in the UI's bottom status line. Some read-only dashboard/catalog reads use defaults on errors (for example, an empty list or zero count), so a database problem may appear as missing data rather than a blocking dialog. Backend initialization currently panics if opening the database or applying schema creation fails.

The UI sends no telemetry and has no remote account/server component. Catalog and collection state persist in SQLite. Remote covers persist in the filesystem cache, while local covers remain at their original paths. The cache is safe to reuse between launches when the same cache root and URL are used.

## 9. Extending the application

### Add a backend operation

Add a method to `backend/src/database/mod.rs` for database behavior, keeping SQL and row mapping in the backend rather than the UI. If the method changes the schema, update the schema and consider how existing `database.db` files will be migrated; `CREATE TABLE IF NOT EXISTS` alone does not modify existing tables.

### Add a type-specific media field

For a new media type, update the `media.type` check constraint, define its detail table and foreign key, add database CRUD methods, initialize that detail row in the UI's media-creation flow, and update metadata input/display. The current UI also maps the seven tabs and type-cycle order explicitly.

### Add or complete a frontend

Keep platform-specific dependencies under target-specific dependency sections in `ui/Cargo.toml`. Add a native Android UI in `ui/src/platform/android.rs` and have it use the shared `backend::init()` API. On Android, provide an application-appropriate writable cache root and a native HTTP implementation or ensure `curl` exists; the current placeholder does neither. Image presentation must also be implemented separately because Kitty's terminal graphics protocol is Linux-terminal-specific.

### Keep UI documentation aligned

`ui/README.md` contains older usage notes and may not reflect every current control or implementation detail. For behavior, this guide and the current source are authoritative; when changing the frontend, update the key handling, help footer, and documentation together.

## 10. Source map

| Concern | Source |
| --- | --- |
| Platform selection and executable entry | `ui/src/main.rs` |
| Linux application state, prompts, actions, dashboard, catalog, cover rendering | `ui/src/platform/linux.rs` |
| Android placeholder | `ui/src/platform/android.rs` |
| Backend assembly | `backend/src/lib.rs` |
| Cache path and remote fetch | `backend/src/image_cache.rs` |
| Database structs and CRUD/query behavior | `backend/src/database/mod.rs` |
| SQLite opening and schema | `backend/src/database/helper/init.rs` |
| Crate dependencies | `backend/Cargo.toml`, `ui/Cargo.toml` |
