use std::path::{Path, PathBuf};

use rusqlite::Connection;

fn non_empty_env(name: &str) -> Option<PathBuf> {
    std::env::var_os(name)
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
}

fn data_root_with_env(xdg_data_home: Option<PathBuf>, home: Option<PathBuf>) -> Option<PathBuf> {
    xdg_data_home.or_else(|| home.map(|dir| dir.join(".local").join("share")))
}

fn resolve_database_path(
    nitrotrack_db: Option<PathBuf>,
    xdg_data_home: Option<PathBuf>,
    home: Option<PathBuf>,
) -> PathBuf {
    if let Some(path) = nitrotrack_db {
        return path;
    }

    match data_root_with_env(xdg_data_home, home) {
        Some(root) => root.join("nitrotrack").join("database.db"),
        None => PathBuf::from("database.db"),
    }
}

/// Resolve the directory used to store installed Seanime extensions.
pub fn extensions_dir() -> PathBuf {
    if let Some(dir) = non_empty_env("NITROTRACK_EXTENSIONS_DIR") {
        return dir;
    }
    match data_root_with_env(non_empty_env("XDG_DATA_HOME"), non_empty_env("HOME")) {
        Some(root) => root.join("nitrotrack").join("extensions"),
        None => PathBuf::from("extensions"),
    }
}

/// Resolve the active SQLite database path from `NITROTRACK_DB` or XDG data directories.
pub fn database_path() -> PathBuf {
    resolve_database_path(
        non_empty_env("NITROTRACK_DB"),
        non_empty_env("XDG_DATA_HOME"),
        non_empty_env("HOME"),
    )
}

// ================== INIT DATABASE =================================================
pub fn init_database() -> Connection {
    let path = database_path();
    init_database_at(&path)
}

/// Open and initialize the SQLite database at `path`, creating parent directories when needed.
pub fn init_database_at(path: &Path) -> Connection {
    if let Some(parent) = path.parent().filter(|parent| !parent.as_os_str().is_empty()) {
        if let Err(err) = std::fs::create_dir_all(parent) {
            panic!("[backend] [database] failed to create {}: {}", parent.display(), err);
        }
    }

    let database = Connection::open(path);
    let database = match database {
        Ok(val) => val,
        Err(err) => panic!("[backend] [database] err ({}): {}", path.display(), err),
    };

    match database.pragma_update(None, "foreign_keys", "ON") {
        Ok(val) => val,
        Err(err) => panic!("err: {}", err),
    };

    match database.execute_batch(SCHEMA) {
        Ok(val) => val,
        Err(err) => panic!("err: {}", err),
    };

    // Add columns introduced by newer versions to existing databases.
    for (table, column, definition) in [
        ("anime", "anilist_url", "TEXT"),
        ("manga", "anilist_url", "TEXT"),
        ("library", "anilist_dirty", "INTEGER NOT NULL DEFAULT 0"),
    ] {
        let exists: bool = database
            .prepare(&format!("PRAGMA table_info({table})"))
            .and_then(|mut statement| {
                statement.query_map([], |row| row.get::<_, String>(1))?.collect::<rusqlite::Result<Vec<_>>>()
            })
            .expect("inspect database columns")
            .iter()
            .any(|name| name == column);
        if !exists {
            database
                .execute_batch(&format!("ALTER TABLE {table} ADD COLUMN {column} {definition}"))
                .expect("migrate database column");
        }
    }

    database
}

// ==========================================
// DATABASE SCHEMA
// ==========================================

const SCHEMA: &str = r#"

PRAGMA foreign_keys = ON;

-- Common media information
CREATE TABLE IF NOT EXISTS media (
    id INTEGER PRIMARY KEY AUTOINCREMENT,

    type TEXT NOT NULL CHECK (
        type IN ('anime', 'manga', 'novel', 'movie', 'game')
    ),

    title TEXT NOT NULL,
    description TEXT,
    release_year INTEGER,
    cover_url TEXT
);

-- Anime
CREATE TABLE IF NOT EXISTS anime (
    media_id INTEGER PRIMARY KEY REFERENCES media(id)
        ON DELETE CASCADE,

    total_episodes INTEGER,
    episode_duration INTEGER,
    season TEXT,
    anilist_url TEXT
);

-- Manga
CREATE TABLE IF NOT EXISTS manga (
    media_id INTEGER PRIMARY KEY REFERENCES media(id)
        ON DELETE CASCADE,

    total_chapters REAL,
    total_volumes INTEGER,
    publication_status TEXT,
    anilist_url TEXT
);

-- Novel
CREATE TABLE IF NOT EXISTS novel (
    media_id INTEGER PRIMARY KEY REFERENCES media(id)
        ON DELETE CASCADE,

    novel_format TEXT,
    total_chapters REAL,
    total_volumes INTEGER,
    total_pages INTEGER
);

-- Game
CREATE TABLE IF NOT EXISTS game (
    media_id INTEGER PRIMARY KEY REFERENCES media(id)
        ON DELETE CASCADE,

    developer TEXT,
    platform TEXT,
    game_mode TEXT
);

CREATE TABLE IF NOT EXISTS app_settings (
    key TEXT PRIMARY KEY,
    value TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS extensions (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    ext_type TEXT NOT NULL CHECK (
        ext_type IN (
            'onlinestream-provider',
            'manga-provider',
            'anime-torrent-provider'
        )
    ),
    version TEXT NOT NULL,
    lang TEXT NOT NULL DEFAULT 'en',
    language TEXT NOT NULL DEFAULT 'javascript',
    manifest_uri TEXT NOT NULL DEFAULT '',
    enabled INTEGER NOT NULL DEFAULT 1,
    manifest_json TEXT NOT NULL,
    updated_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
);

CREATE TABLE IF NOT EXISTS extension_preferences (
    extension_id TEXT NOT NULL REFERENCES extensions(id)
        ON DELETE CASCADE,
    key TEXT NOT NULL,
    value TEXT NOT NULL,
    PRIMARY KEY (extension_id, key)
);

CREATE TABLE IF NOT EXISTS extension_media_links (
    media_id INTEGER NOT NULL REFERENCES media(id)
        ON DELETE CASCADE,
    extension_id TEXT NOT NULL REFERENCES extensions(id)
        ON DELETE CASCADE,
    provider_media_id TEXT NOT NULL,
    provider_title TEXT,
    PRIMARY KEY (media_id, extension_id)
);

-- Personal library and progress
CREATE TABLE IF NOT EXISTS library (
    id INTEGER PRIMARY KEY AUTOINCREMENT,

    media_id INTEGER NOT NULL UNIQUE REFERENCES media(id)
        ON DELETE CASCADE,

    status TEXT NOT NULL DEFAULT 'planned' CHECK (
        status IN (
            'planned',
            'in_progress',
            'completed',
            'on_hold',
            'dropped'
        )
    ),

    score REAL CHECK (
        score IS NULL OR score BETWEEN 0 AND 10
    ),

    progress REAL NOT NULL DEFAULT 0,
    total_progress REAL,
    progress_unit TEXT,

    start_date TEXT,
    finish_date TEXT,

    is_favorite INTEGER NOT NULL DEFAULT 0,
    notes TEXT,
    anilist_dirty INTEGER NOT NULL DEFAULT 0,

    updated_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
);

"#;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolve_database_path_prefers_override_then_xdg_then_home_then_relative() {
        assert_eq!(
            resolve_database_path(
                Some(PathBuf::from("/custom/my.db")),
                Some(PathBuf::from("/xdg")),
                Some(PathBuf::from("/home/user")),
            ),
            PathBuf::from("/custom/my.db")
        );

        assert_eq!(
            resolve_database_path(
                None,
                Some(PathBuf::from("/xdg")),
                Some(PathBuf::from("/home/user")),
            ),
            PathBuf::from("/xdg/nitrotrack/database.db")
        );

        assert_eq!(
            resolve_database_path(None, None, Some(PathBuf::from("/home/user"))),
            PathBuf::from("/home/user/.local/share/nitrotrack/database.db")
        );

        assert_eq!(
            resolve_database_path(None, None, None),
            PathBuf::from("database.db")
        );
    }

    #[test]
    fn init_database_at_creates_parent_directories_and_schema() {
        let base = std::env::temp_dir().join(format!(
            "nitrotrack-init-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let db_path = base.join("nested").join("nitrotrack").join("database.db");

        let conn = init_database_at(&db_path);
        let tables: Vec<String> = conn
            .prepare("SELECT name FROM sqlite_master WHERE type = 'table' ORDER BY name")
            .unwrap()
            .query_map([], |row| row.get(0))
            .unwrap()
            .collect::<Result<Vec<_>, _>>()
            .unwrap();

        assert!(db_path.is_file());
        assert!(tables.contains(&"media".to_string()));
        assert!(tables.contains(&"library".to_string()));
        assert!(tables.contains(&"app_settings".to_string()));

        drop(conn);
        let _ = std::fs::remove_dir_all(&base);
    }
}

// =====================================================================
