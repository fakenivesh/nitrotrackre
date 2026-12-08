# Nitrotrackre: application guide

This guide describes the application as it exists in this repository. It covers the workspace, startup flow, Linux terminal interface, shared Rust backend, SQLite data model, AniList import and push, cover-image cache, build commands, and current platform limits. It is intended both for someone using the app and for someone extending its code.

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
│       ├── anilist.rs               AniList GraphQL import and push operations
│       ├── image_cache.rs           Persistent remote cover cache
│       ├── extensions/
│       │   ├── mod.rs               Provider adapters, install/load, manga cache management
│       │   ├── manifest.rs          Manifest loading, userConfig substitution, local storage
│       │   ├── runtime.rs           QuickJS execution and oxc TypeScript transpilation
│       │   ├── host_api.rs          JS globals: fetch, LoadDoc, CryptoJS, preferences, console
│       │   ├── types.rs             Seanime provider DTOs and manifest types
│       │   └── vendor/
│       │       └── crypto-js.min.js Bundled CryptoJS runtime
│       └── database/
│           ├── mod.rs               Models and database operations
│           └── helper/
│               └── init.rs          SQLite connection, paths, and schema migrations
├── ui/
│   ├── Cargo.toml
│   └── src/
│       ├── main.rs                  Compile-time platform selection
│       └── platform/
│           ├── linux.rs             Ratatui terminal application and Kitty image loop
│           ├── theme.rs             8 color themes and automatic per-launch theme rotation
│           ├── extensions_ui.rs     Extension Manager and Watch/Read/Torrent modals
│           ├── manga_reader.rs      Kitty Graphics Protocol page & scrollable strip reader
│           └── android.rs           Android placeholder entry point
├── docs/
│   ├── APP_GUIDE.md                 This guide
│   └── SEANIME_EXTENSIONS_PLAN.md   Seanime extension integration architecture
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

The Linux frontend uses Ratatui/Crossterm and embeds the backend as a library; there is no separate backend daemon or network service. The backend opens SQLite in-process at `NITROTRACK_DB` if set, otherwise `$XDG_DATA_HOME/nitrotrack/database.db` (or `~/.local/share/nitrotrack/database.db` when `XDG_DATA_HOME` is unset), falling back to `database.db` in the current directory if neither `XDG_DATA_HOME` nor `HOME` is set. This ensures launching the binary from any working directory uses the same database.

For cover previews, the Linux UI invokes Kitty's `kitten icat` command; for in-TUI manga/manhwa strip reading, `ui/src/platform/manga_reader.rs` emits Kitty Graphics Protocol sequences directly with synchronized output (`\x1b[?2026h` / `\x1b[?2026l`). A terminal supporting Kitty's graphics protocol (plus `kitten` for covers and page mode) is needed for image rendering. Cover downloading and AniList imports invoke `curl`; AniList pushes, Seanime extension `fetch()`, and manga chapter downloads use `ureq`. Online video streaming launches `mpv`, and torrent magnets / fallback opens use `xdg-open`.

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

1. Resolves the database path (`NITROTRACK_DB`, `$XDG_DATA_HOME/nitrotrack/database.db`, `~/.local/share/nitrotrack/database.db`, or `database.db`), creating parent directories if needed, and opens it.
2. Enables SQLite foreign-key enforcement.
3. Runs `CREATE TABLE IF NOT EXISTS` statements for the schema, including `app_settings`, `extensions`, `extension_preferences`, and `extension_media_links`.
4. Checks existing tables and runs startup column migrations (`anime.anilist_url`, `manga.anilist_url`, and `library.anilist_dirty`).

Initialization failures panic rather than being returned to the caller. There is no general migration framework; the AniList URL migration is a specific startup check. Other schema changes still need their own migration logic because `CREATE TABLE IF NOT EXISTS` does not alter an existing table.

### Main database model

The schema has a common `media` table, optional type-specific detail tables, and a `library` table:

| Table | Purpose | Important fields and rules |
| --- | --- | --- |
| `media` | Catalog item common fields | `id`, constrained `type`, required `title`, optional `description`, `release_year`, `cover_url` |
| `anime` | Anime metadata | `media_id` primary/foreign key, `total_episodes`, `episode_duration`, `season`, optional `anilist_url` |
| `manga` | Manga metadata | `media_id` primary/foreign key, `total_chapters`, `total_volumes`, `publication_status`, optional `anilist_url` |
| `novel` | Novel metadata | `media_id` primary/foreign key, `novel_format`, `total_chapters`, `total_volumes`, `total_pages` |
| `game` | Game metadata | `media_id` primary/foreign key, `developer`, `platform`, `game_mode` |
| `library` | A user's tracking entry for catalog media | status, score, progress and unit, total, dates, favorite, notes, `anilist_dirty`, `updated_at` |
| `app_settings` | Small application settings | string `key` and `value`; stores AniList client ID, access token, and `last_theme_index` |
| `extensions` | Installed Seanime extensions | `id`, `name`, `ext_type`, `version`, `lang`, `language`, `manifest_uri`, `enabled`, `manifest_json` |
| `extension_preferences` | Per-extension `userConfig` values | `(extension_id, key)` primary key, string `value` |
| `extension_media_links` | Saved provider matches per catalog item | `(media_id, extension_id)` primary key, `provider_media_id`, `provider_title` |

The allowed media types are `anime`, `manga`, `novel`, `movie`, and `game`. Movie has no dedicated detail table. Type-specific rows use `media_id` as a primary key, so each media item can have at most one row in its matching detail table. Their foreign keys cascade on deletion of the media record.

The library has a unique `media_id`, so one media record can appear in the collection at most once. Deleting a media row also deletes its library row. Removing a library entry does not delete its media catalog record. `clear_library()` removes all collection entries while leaving catalog media intact.

Library statuses are constrained to `planned`, `in_progress`, `completed`, `on_hold`, and `dropped`. Score is either null or between 0 and 10. Progress is a floating point number defaulting to zero; the database schema does not constrain it to be nonnegative, though the update helpers clamp ordinary progress updates/increments/decrements at zero. `updated_at` defaults to the SQLite current timestamp and most library mutations refresh it.

### Database API overview

`backend/src/database/mod.rs` exposes the following groups of methods:

- **Media catalog:** add/update/delete media, existence checks, fetch by ID, list by type, and title search.
- **Type details:** add/update/get/delete anime, manga, novel, and game detail rows.
- **Library membership:** add/remove entries, membership check, clear collection, list collection, fetch an entry.
- **Tracking fields:** status, score, favorite, notes, dates, current progress, total progress, reset, mark complete, and mark planned.
- **AniList integration:** store client settings, find linked library entries, and import one remote entry into the local catalog and library.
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

The Dashboard renders five semantic stat cards (total, completed, in progress, favorites, average score), a completion progress `Gauge`, colored type/status breakdowns, `Recently Updated`, and an interactive `Continue` list (`j`/`k` to select, `Enter` to jump into the catalog, `w` to launch Seanime Watch/Read directly). Pressing `g` picks a random item from the collection.

The All/type views show catalog rows with type and status color coding, progress/total, score, favorite star, and a `[row/total]` position indicator. The side panel shows release year, description, type-specific metadata, and collection fields, with a Kitty cover preview below.

### Themes & Quality-of-Life Features

- **Auto-rotating themes (`ui/src/platform/theme.rs`):** Every startup picks a theme different from the previous run (`last_theme_index` in `app_settings`) from 8 built-in palettes (`Tokyo Night`, `Catppuccin Mocha`, `Gruvbox Dark`, `Nord`, `Dracula`, `Rosé Pine`, `Kanagawa`, `Everforest`). Press `\` anytime to cycle themes live.
- **Help overlay (`?`):** Toggles a categorized shortcut reference modal anywhere.
- **Live search (`/`):** Filters catalog titles as you type; `Esc` restores your previous search.
- **Pre-filled edit prompts (`e`, `m`, `p`, `t`, `v`, `n`, `b`):** Pre-populates current values so small edits don't require retyping existing metadata or URLs.
- **Fast navigation & clipboard/browser actions:** `g`/`Home`, `G`/`End`, `PageUp`/`PageDown`, `Ctrl+u`/`Ctrl+d` in catalog and extension lists; `y` copies the selected title, `Y` copies the AniList URL, and `B` opens the AniList page in your browser (`xdg-open`).
- **Busy spinner & semantic status line:** Animates a header spinner during background cover, AniList, or extension work and colors status messages by severity.

The UI refreshes catalog and collection data repeatedly while the loop runs. When a type, search, or collection filter is active, the current selection is kept within the available row range.

### Keyboard controls

Keys are handled by `handle_key()` in `ui/src/platform/linux.rs`. When a prompt is open, the UI accepts typed characters, Backspace, Enter, and Escape; other navigation keys do not operate the underlying view.

| Key | Where | Action |
| --- | --- | --- |
| `1`…`7` | Anywhere | Switch to Dashboard, All, Anime, Manga, Novel, Movie, Game |
| `Tab` | Anywhere | Advance to the next tab, wrapping back to Dashboard |
| `\` | Anywhere | Cycle the active color theme live |
| `?` | Anywhere | Toggle the keybindings & help overlay |
| `q`, `Esc` | No prompt | Exit the application (or close help) |
| `Esc` | Prompt open | Cancel the prompt (restores prior query for Search) |
| `j` / Down | Catalog / Dashboard Continue | Move selection down |
| `k` / Up | Catalog / Dashboard Continue | Move selection up |
| `g` / `Home`, `G` / `End` | Catalog / Episode & Chapter lists | Jump to first or last row |
| `PageUp`/`PageDown`, `Ctrl+u`/`Ctrl+d` | Catalog (and `PgUp`/`PgDn` in lists) | Jump 10 rows up or down |
| `Enter` | Dashboard Continue / Catalog (anime/manga) | Jump to item in catalog (Dashboard) / open Seanime `w` actions (Catalog) |
| `/` | Anywhere | Open live title search prompt |
| `y` / `Y` / `B` | Catalog | Copy title / copy AniList URL / open AniList URL in browser |
| `a` | Catalog | Add media through type, title, and year prompts |
| `I` | Anywhere | Import a public AniList user's anime and manga list by username |
| `A` | Anywhere | Set an AniList client ID and display the authorization link |
| `T` | Anywhere | Save or replace the AniList access token |
| `U` | Anywhere | Push dirty/selected (or all from Dashboard) linked anime and manga entries to AniList in the background |
| `E` | Anywhere | Open the Seanime Extension Manager |
| `w` | Catalog (anime/manga) | Open Seanime Watch / Read / Torrent provider picker for selected item |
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

### AniList import and push

The AniList integration is manual and one-way per action: `I` imports from AniList into Nitrotrackre; `U` pushes the current local values to AniList. It does not watch for edits or sync automatically. AniList's GraphQL API is called directly by the backend module `backend/src/anilist.rs` using `curl`.

#### Import from a public username

1. Press `I` anywhere and enter the AniList username.
2. The app makes separate public GraphQL requests for the user's anime list and manga list. No login or access token is needed to read a public list.
3. For each entry, it first searches for a local anime/manga row with the same AniList URL. If none exists, it tries an exact case-insensitive title match for the same media type. If neither matches, it creates a catalog record and a library entry.

An import refreshes the matched catalog title, year and cover when AniList provides them, the AniList URL, available episode/chapter total, and local library status, score and progress. Existing exact-title matches can be renamed to AniList's selected English title (or Romaji when English is unavailable). Repeating `I` applies the current AniList values again; it can overwrite local status, score and progress edits. If the app fails while saving entries, earlier entries in that import may already have been saved.

The status and score conversions are:

| AniList | Nitrotrackre |
| --- | --- |
| `PLANNING` | `planned` |
| `CURRENT`, `REPEATING` | `in_progress` |
| `COMPLETED` | `completed` |
| `PAUSED` | `on_hold` |
| `DROPPED` | `dropped` |

The query requests AniList's 100-point score format and divides it by 10 for the local 0–10 score. Import maps AniList progress to local episodes for anime and chapters for manga. The media total becomes the corresponding local total when AniList supplies one; if AniList omits a total, an already saved local total is kept. Locally entered anime season/episode duration and manga volume/publication metadata are retained. Volumes as progress, dates, notes, favorites, repeat count, and custom lists are not imported. If AniList returns no entries across both lists, the app reports that no entries were found.

#### Authorize AniList for pushing

Pushing changes requires an AniList OAuth access token. To create one for this app:

1. In AniList developer settings, create an API application and set its redirect URL to `https://anilist.co/api/v2/oauth/pin`.
2. Press `A` in Nitrotrackre and enter the application's numeric client ID. The app displays an authorization link; open it in a browser and approve access.
3. Press `T` and paste the access token displayed after authorization. The prompt also accepts a full URL containing `access_token`.
4. Press `U` whenever you want to push local changes.

AniList supports this implicit authorization flow for client-side apps and requires bearer-token authorization for mutations ([AniList authentication guide](https://docs.anilist.co/guide/auth/)). Tokens are long-lived (currently one year) and are not refreshed by Nitrotrackre; repeat authorization and token entry when one expires. AniList does not support OAuth scopes, so the token grants broad access to the account's data. To revoke access, remove/revoke the application through AniList account settings. Revoking it does not remove the old token string from SQLite; replace it with a new token if you authorize again.

The client ID and access token are stored in the `app_settings` table in the active `database.db`. The database stores the token as ordinary SQLite text, without encryption. Treat that database file as sensitive and restrict filesystem access accordingly. Re-entering the client ID or token replaces the stored value.

#### Push behavior and field mapping

`U` runs asynchronously on a background worker thread and sends `SaveMediaListEntry` mutations via `ureq` (`backend/src/anilist.rs`):

- Local mutations (`add_to_library`, status, score, progress edits, `mark_completed`, and updating `anilist_url`) set `library.anilist_dirty = 1`.
- Pressing `U` pushes all dirty entries. In Catalog view, if a linked anime/manga item is selected, it is also included so pressing `U` on a single item pushes it immediately. From Dashboard when zero entries are dirty, `U` falls back to pushing all linked anime/manga entries.
- Successful pushes clear `anilist_dirty = 0` for each synced entry.
- Entries with `score = None` send integer `0` for `scoreRaw` (AniList rejects `null` with HTTP 400 validation errors).
- HTTP `429` rate-limit responses wait according to `Retry-After` and retry, and `X-RateLimit-Remaining <= 2` triggers brief pacing. HTTP `401` surfaces an authorization prompt error immediately.

| Nitrotrackre | AniList | Notes |
| --- | --- | --- |
| `planned` | `PLANNING` | |
| `in_progress` | `CURRENT` | |
| `completed` | `COMPLETED` | |
| `on_hold` | `PAUSED` | |
| `dropped` | `DROPPED` | |
| Score 0–10 | `scoreRaw` 0–100 | Local score multiplied by 10 (`0` when unset) |
| Progress | `progress` | Rounded to a whole episode/chapter |

Push does not update totals, volumes, dates, notes, favorites, or custom lists; it does not remove remote list entries when a local item is removed. If one push entry fails, the operation reports the number that succeeded plus the first error (stopping early on `401 Unauthorized`). Import again with `I` to bring remote values back into Nitrotrackre; doing so overwrites the overlapping local fields listed above.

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

## 8. Seanime extensions & in-TUI manga/manhwa reader

Nitrotrackre supports Seanime `onlinestream-provider`, `manga-provider`, and `anime-torrent-provider` extensions (`backend/src/extensions/`). See [SEANIME_EXTENSIONS_PLAN.md](SEANIME_EXTENSIONS_PLAN.md) for the full schema and runtime design.

- **Storage:** Manifests and payloads are saved under `$NITROTRACK_EXTENSIONS_DIR`, `$XDG_DATA_HOME/nitrotrack/extensions/<id>/`, or `~/.local/share/nitrotrack/extensions/<id>/`.
- **Execution:** JavaScript runs inside QuickJS (`rquickjs`); TypeScript payloads are transpiled first with `oxc`. Extensions receive Seanime host globals (`fetch`, `LoadDoc`/`Doc`, vendored `CryptoJS`, `$getUserPreference`, `URL`/`URLSearchParams`, `FormData`, `atob`/`btoa`, `console`).
- **Extension Manager (`E`):** Install from `manifest.json` URL or local path (`i`), toggle enabled (`Space`/`Enter`), edit preferences (`c` with `key=value`), uninstall (`d`), or clear all downloaded manga chapter caches (`x`).
- **Watch / Read / Torrent (`w` on anime or manga):**
  - **Online stream:** Searches/links the title, loads episodes/servers/sources, and spawns `mpv` with `--http-header-fields` and `--sub-file`, then prompts to sync progress.
  - **Anime torrent:** Runs `smartSearch` (if supported) or `search`, resolves magnet links, copies to clipboard (`wl-copy`/`xclip`/`xsel`), and invokes `xdg-open`.
  - **Manga / Manhwa reader (`ui/src/platform/manga_reader.rs`):**
    - Downloads chapter pages to `$NITROTRACK_MANGA_CACHE_DIR` / `$XDG_CACHE_HOME/nitrotrack/manga/<ext-id>/<chapter>/` (writing a `.complete` marker when all pages finish).
    - Auto-detects tall webtoon/manhwa strips (`height > width * 2.2`) to open in **continuous vertical Scroll mode**, while standard pages default to **Page mode** (`m` toggles modes).
    - Strip mode normalizes segments to the median chapter width, crops a viewport-matched slice, and renders raw RGB frames atomically via Kitty Graphics Protocol (`a=T,f=24,i=4242,r=<rows>,C=1,q=2`) inside synchronized output (`\x1b[?2026h`…`\x1b[?2026l`) for flicker-free scrolling with 1:1 aspect ratio. `+`/`-` adjusts centered column width (`25%`–`100%`).
    - Automatically pre-downloads the next chapter in the background while reading; `]`/`[` switches chapters immediately when cached.
    - In the chapter list (`ChapterList`), cached chapters are tagged `[cached]`; `d` deletes the selected chapter's cache and `D` clears all cached chapters for that extension.

## 9. Error handling and persistence notes

Database query/update errors generally appear as text in the UI's bottom status line. Some read-only dashboard/catalog reads use defaults on errors (for example, an empty list or zero count), so a database problem may appear as missing data rather than a blocking dialog. Backend initialization currently panics if opening the database or applying schema creation fails.

The UI sends no telemetry and has no Nitrotrackre-operated account/server component. When the user invokes AniList import or push, the app sends the corresponding GraphQL request to AniList; push requests include the stored bearer token. Catalog, collection state, and AniList OAuth settings persist in SQLite. The access token is stored as plaintext in the active database file, so that file should be protected as a credential. Remote covers persist in the filesystem cache, while local covers remain at their original paths. The cache is safe to reuse between launches when the same cache root and URL are used.

## 10. Extending the application

### Add a backend operation

Add a method to `backend/src/database/mod.rs` for database behavior, keeping SQL and row mapping in the backend rather than the UI. If the method changes the schema, update the schema and consider how existing `database.db` files will be migrated; `CREATE TABLE IF NOT EXISTS` alone does not modify existing tables.

### Add a type-specific media field

For a new media type, update the `media.type` check constraint, define its detail table and foreign key, add database CRUD methods, initialize that detail row in the UI's media-creation flow, and update metadata input/display. The current UI also maps the seven tabs and type-cycle order explicitly.

### Add or complete a frontend

Keep platform-specific dependencies under target-specific dependency sections in `ui/Cargo.toml`. Add a native Android UI in `ui/src/platform/android.rs` and have it use the shared `backend::init()` API. On Android, provide an application-appropriate writable cache root and a native HTTP implementation or ensure `curl` exists; the current placeholder does neither. Image presentation must also be implemented separately because Kitty's terminal graphics protocol is Linux-terminal-specific.

### Keep UI documentation aligned

`ui/README.md` contains older usage notes and may not reflect every current control or implementation detail. For behavior, this guide and the current source are authoritative; when changing the frontend, update the key handling, help footer, and documentation together.

## 11. Source map

| Concern | Source |
| --- | --- |
| Platform selection and executable entry | `ui/src/main.rs` |
| Linux application state, prompts, dashboard, catalog, cover rendering | `ui/src/platform/linux.rs` |
| Color palettes and per-launch theme rotation | `ui/src/platform/theme.rs` |
| Seanime extension manager and Watch/Read/Torrent TUI flows | `ui/src/platform/extensions_ui.rs` |
| Kitty Graphics Protocol page & scrollable manhwa strip reader | `ui/src/platform/manga_reader.rs` |
| Android placeholder | `ui/src/platform/android.rs` |
| Backend assembly | `backend/src/lib.rs` |
| AniList GraphQL import and rate-limited push | `backend/src/anilist.rs` |
| Seanime extension manager, manifest loader, JS/TS runtime, host APIs | `backend/src/extensions/*` |
| Cache path and remote fetch | `backend/src/image_cache.rs` |
| Database structs and CRUD/query behavior | `backend/src/database/mod.rs` |
| SQLite opening, XDG path resolution, and schema migrations | `backend/src/database/helper/init.rs` |
| Crate dependencies | `backend/Cargo.toml`, `ui/Cargo.toml` |
