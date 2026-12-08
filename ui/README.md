# Nitrotrack UI

This crate is the Linux terminal interface for Nitrotrack. It provides a dashboard and an All view that combines the media catalog with collection management. The interface is built with Ratatui and Crossterm; data is stored by the sibling `backend` crate.

## Run the application

Run the UI from this directory:

```sh
cargo run
```

The UI currently targets Linux. It starts on the Dashboard. Use `1` through `7` to switch between Dashboard, All media, and separate Anime, Manga, Novel, Movie, and Game tabs. The All view combines the media catalog with collection management. `Tab` cycles through these views, and `q` or `Esc` exits.

## Cover photos

Each media record has a `cover_url` field in the database. The UI stores a cover as either a local image path or an HTTP/HTTPS URL. It saves the entered value; it does not copy local images into the project or database.

### Set a cover while adding media

1. Open All (`2`) or a type tab (`3`–`7`).
2. Press `a`, then enter the media type, title, and optional release year.
3. After the new record is added to your collection, the **Cover photo** prompt appears.
4. Enter a local path or an image URL, then press `Enter` to save it. For example:

   ```text
   /home/alex/Pictures/my-show-cover.jpg
   https://example.com/images/my-show-cover.jpg
   ```

5. Leave the prompt empty to keep the current value (for a new record, that means no cover is set).

### Change a cover

In All, move to the media item with the arrow keys or `j`/`k`.

- Press `u` to enter or replace its cover path or URL. An empty value keeps the existing cover. Its cover appears automatically beneath the selected media's details.

### Rendering behavior

The UI uses Kitty's `kitten icat` to draw the selected cover beneath its details. Kitty must be installed and the UI must run in a Kitty terminal with graphics support enabled. HTTP/HTTPS covers download on a background thread, so the TUI remains responsive while they load. Downloads are cached under `$XDG_CACHE_HOME/nitrotrack/covers`, or `~/.cache/nitrotrack/covers` when `XDG_CACHE_HOME` is not set, and reused on later visits.

If the cover cannot be shown, check that its path exists or its URL is reachable and that Kitty's graphics protocol is available in the terminal.

## Main controls

The All view combines collection management with the media catalog. Press `x` or `h` to cycle the media type or collection status filter, `F` to show favorites, and `l` to cycle all media, collection items, and available items. Press `o` to cycle recently updated, title, score, progress, and release year sorting, and `O` to switch ascending/descending order. These filters can be combined with search; `0` clears them.

| Key | View | Action |
| --- | --- | --- |
| `1` / `2` | Any | Dashboard / All media |
| `3` / `4` / `5` | Any | Anime / Manga / Novel tabs |
| `6` / `7` | Any | Movie / Game tabs |
| `Tab` | Any | Cycle views |
| `q` / `Esc` | Any | Quit (or cancel an open prompt) |
| `a` | All media | Add media |
| `/` | Any | Search |
| `j` / `k` or arrow keys | All media | Select an item |
| `u` | All media | Set or change cover photo |
| `x` / `h` / `F` / `l` | All media | Filter by type / status / favorites / collection membership |
| `o` / `O` | All media | Choose sort field / sort order |
| `c` / `d` | All media | Add to / remove from collection |
| `f` | All media | Toggle favorite |
| `0` | All media | Clear search and filters |
| `e` / `m` / `u` | All media | Rename / edit details / set cover |
| `p` / `t` / `r` | All media | Edit progress / total / reset progress |
| `+` / `-` / `s` | All media | Adjust progress / cycle status |
| `C` / `P` | All media | Mark complete / planned |
| `v` / `n` / `b` | All media | Edit score / notes / dates |
| `X` | All media | Clear the collection |

The footer in each view lists its view-specific controls.

## AniList

Press `I` and enter a public AniList username to import anime and manga entries. Import is manual and may replace the matching local item's status, progress, and score with the values from AniList.

To push edits back, create an AniList API application with redirect URL `https://anilist.co/api/v2/oauth/pin`. Press `A` and enter its client ID, open the authorization URL shown by Nitrotrackre, and approve access. Then press `T` and paste the access token from AniList. Press `U` to push every linked anime and manga item in the local collection. The token is saved in the local SQLite database as plaintext. Push requires internet access and `curl`; entries without an AniList URL are skipped. Push is manual, does not delete remote entries, and does not sync fields other than status, score, and progress. See the [application guide](../docs/APP_GUIDE.md#anilist-import-and-push) for setup, mappings, and limitations.
