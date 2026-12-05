use rusqlite::{Connection, Result, params};

// ===========================
pub struct Database {
    database: Connection,
}

// ===========================
// LIBRARY MODEL
// ===========================
#[derive(Debug)]
pub struct LibraryItem {
    pub library_id: i64,
    pub media_id: i64,

    pub media_type: String,
    pub title: String,

    pub status: String,
    pub score: Option<f64>,

    pub progress: f64,
    pub total_progress: Option<f64>,
    pub progress_unit: Option<String>,

    pub percentage: Option<f64>,
}
// ===========================
impl Database {
    // -----------------------
    pub fn init() -> Self {
        let database_init = init_database();
        Self {
            database: database_init,
        }
    }

    // ===========================
    // ADD MEDIA
    // ===========================
    pub fn add_media(
        &self,
        media_type: &str,
        title: &str,
        description: Option<&str>,
        release_year: Option<i32>,
        cover_url: Option<&str>,
    ) -> Result<i64> {
        self.database.execute(
            "INSERT INTO media
            (type, title, description, release_year, cover_url)
            VALUES (?1, ?2, ?3, ?4, ?5)",
            params![media_type, title, description, release_year, cover_url],
        )?;

        Ok(self.database.last_insert_rowid())
    }

    // ===========================
    // ANIME
    // ===========================
    pub fn add_anime(
        &self,
        media_id: i64,
        total_episodes: Option<i64>,
        episode_duration: Option<i64>,
        season: Option<&str>,
    ) -> Result<()> {
        self.database.execute(
            "INSERT INTO anime
            (media_id, total_episodes, episode_duration, season)
            VALUES (?1, ?2, ?3, ?4)",
            params![media_id, total_episodes, episode_duration, season],
        )?;

        Ok(())
    }

    // ===========================
    // MANGA
    // ===========================
    pub fn add_manga(
        &self,
        media_id: i64,
        total_chapters: Option<f64>,
        total_volumes: Option<i64>,
        publication_status: Option<&str>,
    ) -> Result<()> {
        self.database.execute(
            "INSERT INTO manga
            (media_id, total_chapters, total_volumes, publication_status)
            VALUES (?1, ?2, ?3, ?4)",
            params![media_id, total_chapters, total_volumes, publication_status],
        )?;

        Ok(())
    }

    // ===========================
    // NOVEL
    // ===========================
    pub fn add_novel(
        &self,
        media_id: i64,
        novel_format: Option<&str>,
        total_chapters: Option<f64>,
        total_volumes: Option<i64>,
        total_pages: Option<i64>,
    ) -> Result<()> {
        self.database.execute(
            "INSERT INTO novel
            (media_id, novel_format, total_chapters, total_volumes, total_pages)
            VALUES (?1, ?2, ?3, ?4, ?5)",
            params![
                media_id,
                novel_format,
                total_chapters,
                total_volumes,
                total_pages
            ],
        )?;

        Ok(())
    }

    // ===========================
    // GAME
    // ===========================
    pub fn add_game(
        &self,
        media_id: i64,
        developer: Option<&str>,
        platform: Option<&str>,
        game_mode: Option<&str>,
    ) -> Result<()> {
        self.database.execute(
            "INSERT INTO game
            (media_id, developer, platform, game_mode)
            VALUES (?1, ?2, ?3, ?4)",
            params![media_id, developer, platform, game_mode],
        )?;

        Ok(())
    }

    // ===========================
    // ADD TO LIBRARY
    // ===========================
    pub fn add_to_library(&self, media_id: i64) -> Result<i64> {
        self.database.execute(
            "INSERT INTO library (media_id)
            VALUES (?1)",
            [media_id],
        )?;

        Ok(self.database.last_insert_rowid())
    }

    // ===========================
    // UPDATE PROGRESS
    // ===========================
    pub fn update_progress(
        &self,
        library_id: i64,
        progress: f64,
        total_progress: Option<f64>,
        progress_unit: &str,
    ) -> Result<()> {
        self.database.execute(
            "UPDATE library
            SET progress = ?1,
                total_progress = ?2,
                progress_unit = ?3,
                updated_at = CURRENT_TIMESTAMP
            WHERE id = ?4",
            params![progress, total_progress, progress_unit, library_id],
        )?;

        Ok(())
    }

    // ===========================
    // UPDATE STATUS
    // ===========================
    pub fn update_status(&self, library_id: i64, status: &str) -> Result<()> {
        self.database.execute(
            "UPDATE library
            SET status = ?1,
                updated_at = CURRENT_TIMESTAMP
            WHERE id = ?2",
            params![status, library_id],
        )?;

        Ok(())
    }

    // ===========================
    // UPDATE SCORE
    // ===========================
    pub fn update_score(&self, library_id: i64, score: Option<f64>) -> Result<()> {
        self.database.execute(
            "UPDATE library
            SET score = ?1,
                updated_at = CURRENT_TIMESTAMP
            WHERE id = ?2",
            params![score, library_id],
        )?;

        Ok(())
    }

    // ===========================
    // UPDATE FAVORITE
    // ===========================
    pub fn update_favorite(&self, library_id: i64, favorite: bool) -> Result<()> {
        self.database.execute(
            "UPDATE library
            SET is_favorite = ?1,
                updated_at = CURRENT_TIMESTAMP
            WHERE id = ?2",
            params![favorite, library_id],
        )?;

        Ok(())
    }

    // ===========================
    // UPDATE NOTES
    // ===========================
    pub fn update_notes(&self, library_id: i64, notes: Option<&str>) -> Result<()> {
        self.database.execute(
            "UPDATE library
            SET notes = ?1,
                updated_at = CURRENT_TIMESTAMP
            WHERE id = ?2",
            params![notes, library_id],
        )?;

        Ok(())
    }

    // ===========================
    // GET LIBRARY
    // ===========================
    pub fn get_library(&self) -> Result<Vec<LibraryItem>> {
        let mut statement = self.database.prepare(
            "SELECT
                l.id,
                m.id,
                m.type,
                m.title,
                l.status,
                l.score,
                l.progress,
                l.total_progress,
                l.progress_unit,
                CASE
                    WHEN l.total_progress > 0
                    THEN ROUND(
                        l.progress * 100.0 / l.total_progress,
                        1
                    )
                    ELSE NULL
                END
            FROM library l
            JOIN media m ON m.id = l.media_id
            ORDER BY l.updated_at DESC",
        )?;

        let rows = statement.query_map([], |row| {
            Ok(LibraryItem {
                library_id: row.get(0)?,
                media_id: row.get(1)?,
                media_type: row.get(2)?,
                title: row.get(3)?,
                status: row.get(4)?,
                score: row.get(5)?,
                progress: row.get(6)?,
                total_progress: row.get(7)?,
                progress_unit: row.get(8)?,
                percentage: row.get(9)?,
            })
        })?;

        rows.collect()
    }
}

// =============================
fn init_database() -> Connection {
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
    season TEXT
);

-- Manga
CREATE TABLE IF NOT EXISTS manga (
    media_id INTEGER PRIMARY KEY REFERENCES media(id)
        ON DELETE CASCADE,

    total_chapters REAL,
    total_volumes INTEGER,
    publication_status TEXT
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
