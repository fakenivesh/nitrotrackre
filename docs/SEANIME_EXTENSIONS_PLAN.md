# Seanime Extensions Architecture & Implementation

This document defines the architecture, data models, runtime shims, and UI workflows for running **Seanime** extensions inside **Nitrotrackre**.

## 1. Supported Scope

Only the three media-provider extension types are supported:

1. **`onlinestream-provider`**
   - Required methods: `getSettings()`, `search(opts)`, `findEpisodes(id)`, `findEpisodeServer(episode, server)`
   - Optional method: `getEpisodeServers()`
   - Output: video stream URLs (`m3u8` / `mp4` / `unknown`), HTTP request headers (`Referer`, `User-Agent`, etc.), and subtitle tracks.
2. **`manga-provider`**
   - Required methods: `getSettings()`, `search(opts)`, `findChapters(id)`, `findChapterPages(id)`
   - Output: chapter list and chapter page image URLs + required HTTP headers.
3. **`anime-torrent-provider`**
   - Required methods: `getSettings()`, `search(opts)`, `smartSearch(opts)`, `getTorrentMagnetLink(torrent)`
   - Optional methods: `getTorrentInfoHash(torrent)`, `getLatest()`
   - Output: torrent metadata, info hashes, and magnet links.

Out of scope: Seanime `plugin` and `custom-source` extensions (which target Seanime's Go HTTP server, tray, and React frontend).

---

## 2. Storage & Database Design

### Filesystem Layout
Following Nitrotrackre's XDG conventions (`backend/src/database/helper/init.rs` and `backend/src/image_cache.rs`):

- Installed extensions: `$XDG_DATA_HOME/nitrotrack/extensions/<extension-id>/`
  - `manifest.json` — original Seanime manifest metadata
  - `code.js` (or `.ts`) — cached extension payload
- Downloaded manga pages (for external viewing): `$XDG_CACHE_HOME/nitrotrack/manga/<extension-id>/<sanitized-chapter-id>/`

### SQLite Tables (`backend/src/database/helper/init.rs`)
Added cleanly via `CREATE TABLE IF NOT EXISTS` migrations:

- `extensions`:
  - `id TEXT PRIMARY KEY`
  - `name TEXT NOT NULL`
  - `ext_type TEXT NOT NULL CHECK (ext_type IN ('onlinestream-provider', 'manga-provider', 'anime-torrent-provider'))`
  - `version TEXT NOT NULL`
  - `lang TEXT NOT NULL`
  - `language TEXT NOT NULL` (`javascript` | `typescript`)
  - `manifest_uri TEXT`
  - `enabled INTEGER NOT NULL DEFAULT 1`
  - `manifest_json TEXT NOT NULL`
  - `updated_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP`
- `extension_preferences`:
  - `extension_id TEXT NOT NULL REFERENCES extensions(id) ON DELETE CASCADE`
  - `key TEXT NOT NULL`
  - `value TEXT NOT NULL`
  - `PRIMARY KEY (extension_id, key)`
- `extension_media_links`:
  - `media_id INTEGER NOT NULL REFERENCES media(id) ON DELETE CASCADE`
  - `extension_id TEXT NOT NULL REFERENCES extensions(id) ON DELETE CASCADE`
  - `provider_media_id TEXT NOT NULL`
  - `provider_title TEXT`
  - `PRIMARY KEY (media_id, extension_id)`

---

## 3. Backend Architecture (`backend/src/extensions/`)

```text
backend/src/extensions/
├── mod.rs         # ExtensionManager: install, list, remove, toggle, preferences, dispatch
├── manifest.rs    # Seanime Manifest / UserConfig serde types + payload loading
├── runtime.rs     # Embedded QuickJS VM (rquickjs) + TypeScript transpilation (oxc)
├── host_api.rs    # JS globals: fetch, LoadDoc (scraper), CryptoJS, $getUserPreference, console
└── types.rs       # Typed Rust structs matching Seanime's hibike provider contracts
```

### Runtime & Host APIs
- **JavaScript engine:** `rquickjs` (QuickJS) executes ES2020+ code and `async`/`await` Promises cleanly inside Rust without spawning an external JS runtime.
- **TypeScript support:** When `manifest.language == "typescript"`, `oxc` (`oxc_parser` + `oxc_transformer` + `oxc_codegen`) strips TypeScript types into plain JavaScript before evaluation.
- **`userConfig` substitution:** Both `{{fieldName}}` template substitution in the payload and `$getUserPreference(key)` at runtime read saved values (or field `default`s) from `extension_preferences`.
- **Globals injected into every extension VM:**
  - `fetch(url, init)` — HTTP client (`GET`/`POST`/headers/body) returning `{ ok, status, statusText, url, headers, text(), json() }`.
  - `LoadDoc(html)` / `new Doc(html)` — Cheerio-like HTML selector API backed by `scraper` (`find`, `children`, `parent`, `parents`, `closest`, `first`, `last`, `eq`, `filter`, `not`, `is`, `has`, `next`, `prev`, `siblings`, `each`, `map`, `text`, `html`, `attr`, `attrs`, `data`, `length`).
  - `CryptoJS` — embedded `crypto-js` bundle supporting AES, MD5, SHA1, SHA256, HMAC, Base64, Utf8, Hex, and Latin1 encoders commonly used by streaming and manga extensions.
  - `console` (`log`, `info`, `warn`, `error`, `debug`) — recorded in an in-memory log buffer per run for TUI diagnostics.
  - Helper stubs/utilities (`$toString`, `$toBytes`, `$isOffline`, `$sleep`, `URL`, `URLSearchParams`).

---

## 4. Provider Contracts (`extensions/types.rs`)

### `onlinestream-provider`
- `getSettings() -> OnlineStreamSettings { episodeServers: Vec<String>, supportsDub: bool }`
- `search(OnlineStreamSearchOptions) -> Vec<OnlineStreamSearchResult>`
- `findEpisodes(id: &str) -> Vec<EpisodeDetails>`
- `findEpisodeServer(episode: &EpisodeDetails, server: &str) -> EpisodeServer`
  - Returns `server`, `headers`, and `videoSources` (`url`, `type`, `label`, `quality`, `subtitles`).

### `manga-provider`
- `getSettings() -> MangaSettings { supportsMultiScanlator: bool, supportsMultiLanguage: bool }`
- `search(MangaSearchOptions) -> Vec<MangaSearchResult>`
- `findChapters(id: &str) -> Vec<ChapterDetails>`
- `findChapterPages(id: &str) -> Vec<ChapterPage>`
  - Returns `url`, `index`, and `headers`.

### `anime-torrent-provider`
- `getSettings() -> AnimeTorrentSettings { canSmartSearch: bool, smartSearchFilters: Vec<String>, supportsAdult: bool, providerType: String }`
- `search(AnimeTorrentSearchOptions) -> Vec<AnimeTorrent>`
- `smartSearch(AnimeTorrentSmartSearchOptions) -> Vec<AnimeTorrent>`
- `getTorrentMagnetLink(torrent: &AnimeTorrent) -> String`

---

## 5. Linux TUI Workflow (`ui/src/platform/extensions_ui.rs`, `manga_reader.rs`)

1. **Extension Management (`E`):**
   - Modal list to install from a `manifest.json` URL or local path (`i`), toggle enable/disable (`Space`/`Enter`), edit user config values (`c`), remove an extension (`d`), or clear all downloaded manga caches (`x`).
2. **Watch / Read / Torrent Action (`w` on a catalog/library item):**
   - Runs provider operations on a background thread over `mpsc` so the TUI stays responsive.
   - **Anime (`onlinestream-provider`):**
     - Choose extension -> reuse linked `provider_media_id` or pick from `search()` -> pick episode (defaults to next episode `floor(progress) + 1`) -> pick server/quality -> launch `mpv` with stream URL, `--http-header-fields`, and `--sub-file` -> prompt to sync episode progress on exit.
   - **Manga / Manhwa (`manga-provider`):**
     - Choose extension -> reuse link or pick from `search()` -> pick chapter (`[cached]` indicates local cache; `d` deletes selected chapter cache; `D` clears all cached chapters for that provider).
     - Downloads `ChapterPage` images with page `headers` into `$XDG_CACHE_HOME/nitrotrack/manga/<ext-id>/<chapter>/` (writing `.complete` on completion) and opens the in-TUI reader (`manga_reader.rs`).
     - Automatically pre-downloads the next chapter in the background while reading; `]`/`[` switches chapters.
     - Tall strips (`height > width * 2.2`) auto-open in continuous vertical **Scroll mode** rendered atomically via Kitty Graphics Protocol (`a=T,f=24,i=4242,r=<rows>,C=1,q=2`) inside synchronized output (`\x1b[?2026h`…`\x1b[?2026l`) with auto portrait column width (`+`/`-` zoom) and `m` to toggle **Page mode**.
   - **Anime Torrents (`anime-torrent-provider`):**
     - Choose extension -> `smartSearch()` (if `canSmartSearch`) or `search()` -> pick torrent -> resolve `getTorrentMagnetLink()` -> copy to clipboard (`wl-copy`/`xclip`/`xsel`) and open magnet URI via `xdg-open`.

---

## 6. Verification Plan
- Unit tests in `backend`:
  - Manifest parsing, `userConfig` placeholder & `$getUserPreference` resolution.
  - TypeScript -> JS transpilation.
  - `LoadDoc` DOM traversal & `CryptoJS` helpers.
  - Mocked `onlinestream-provider`, `manga-provider`, and `anime-torrent-provider` end-to-end execution in QuickJS.
  - SQLite persistence for extensions, preferences, and media links.
- Build verification:
  - `cargo test --manifest-path backend/Cargo.toml`
  - `cargo check --manifest-path ui/Cargo.toml`
  - `cargo build --release --manifest-path ui/Cargo.toml`
