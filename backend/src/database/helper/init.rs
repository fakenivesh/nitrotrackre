use rusqlite::Connection;

// ================== INIT DATABASE =================================================
pub fn init_database() -> Connection {
    let database = Connection::open("database.db");
    let database = match database {
        Ok(val) => val,
        Err(err) => panic!("[backend] [database] err: {}", err),
    };

    match database.pragma_update(None, "foreign_keys", "ON") {
        Ok(val) => val,
        Err(err) => panic!("err: {}", err),
    };

    match database.execute_batch(SCHEMA) {
        Ok(val) => val,
        Err(err) => panic!("err: {}", err),
    };

    // Add AniList URL fields to databases created by older versions.
    for (table, column) in [("anime", "anilist_url"), ("manga", "anilist_url")] {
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
                .execute_batch(&format!("ALTER TABLE {table} ADD COLUMN {column} TEXT"))
                .expect("add AniList URL column");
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

    updated_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
);

"#;

// =====================================================================
