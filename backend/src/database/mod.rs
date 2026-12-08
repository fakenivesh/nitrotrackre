use rusqlite::{Connection, OptionalExtension, Result, params};

mod helper;

// ===========================
// LIBRARY MODEL
// ===========================
#[derive(Debug, Clone)]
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
    pub is_favorite: bool,
    pub notes: Option<String>,
}

#[derive(Debug, Default)]
pub struct Statistics {
    pub total_count: i64,
    pub completed_count: i64,
    pub in_progress_count: i64,
    pub favorite_count: i64,
    pub average_score: Option<f64>,
}

#[derive(Debug, Clone)]
pub struct AniListSyncEntry {
    pub media_id: i64,
    pub media_type: String,
    pub anilist_id: i64,
    pub status: String,
    pub score: Option<f64>,
    pub progress: f64,
}

#[derive(Debug, Clone)]
pub struct InstalledExtension {
    pub id: String,
    pub name: String,
    pub ext_type: String,
    pub version: String,
    pub lang: String,
    pub language: String,
    pub manifest_uri: String,
    pub enabled: bool,
    pub manifest_json: String,
}

#[derive(Debug, Clone)]
pub struct ExtensionMediaLink {
    pub media_id: i64,
    pub extension_id: String,
    pub provider_media_id: String,
    pub provider_title: Option<String>,
}

// ===========================
pub fn extensions_dir() -> std::path::PathBuf {
    helper::init::extensions_dir()
}

pub struct Database {
    database: Connection,
}

impl Database {
    pub fn init() -> Self {
        Self {
            database: helper::init::init_database(),
        }
    }

    /// Initialize a database connection at an explicit filesystem path.
    pub fn init_at(path: impl AsRef<std::path::Path>) -> Self {
        Self {
            database: helper::init::init_database_at(path.as_ref()),
        }
    }

    // ==============================================================
    // Manage media

    pub fn add_media(
        &self,
        media_type: &str,
        title: &str,
        description: Option<&str>,
        release_year: Option<i32>,
        cover_url: Option<&str>,
    ) -> Result<i64> {
        self.database.execute(
            "INSERT INTO media (type, title, description, release_year, cover_url) VALUES (?1, ?2, ?3, ?4, ?5)",
            params![media_type, title, description, release_year, cover_url],
        )?;
        Ok(self.database.last_insert_rowid())
    }

    pub fn update_media(
        &self,
        media_id: i64,
        media_type: &str,
        title: &str,
        description: Option<&str>,
        release_year: Option<i32>,
        cover_url: Option<&str>,
    ) -> Result<bool> {
        Ok(self.database.execute(
            "UPDATE media SET type = ?1, title = ?2, description = ?3, release_year = ?4, cover_url = ?5 WHERE id = ?6",
            params![media_type, title, description, release_year, cover_url, media_id],
        )? > 0)
    }

    pub fn delete_media(&self, media_id: i64) -> Result<bool> {
        Ok(self
            .database
            .execute("DELETE FROM media WHERE id = ?1", [media_id])?
            > 0)
    }

    pub fn media_exists(&self, media_id: i64) -> Result<bool> {
        self.database.query_row(
            "SELECT EXISTS(SELECT 1 FROM media WHERE id = ?1)",
            [media_id],
            |row| row.get(0),
        )
    }

    pub fn set_setting(&self, key: &str, value: &str) -> Result<()> {
        self.database.execute("INSERT INTO app_settings(key, value) VALUES (?1, ?2) ON CONFLICT(key) DO UPDATE SET value=excluded.value", params![key, value])?;
        Ok(())
    }

    pub fn get_setting(&self, key: &str) -> Result<Option<String>> {
        self.database.query_row("SELECT value FROM app_settings WHERE key=?1", [key], |r| r.get(0)).optional()
    }

    fn query_anilist_sync_entries(&self, where_clause: &str) -> Result<Vec<AniListSyncEntry>> {
        let sql = format!(
            "SELECT m.id, m.type, COALESCE(a.anilist_url, g.anilist_url), l.status, l.score, l.progress
             FROM library l
             JOIN media m ON m.id=l.media_id
             LEFT JOIN anime a ON m.type='anime' AND a.media_id=m.id
             LEFT JOIN manga g ON m.type='manga' AND g.media_id=m.id
             WHERE m.type IN ('anime','manga') {where_clause}
             ORDER BY m.title COLLATE NOCASE"
        );
        let mut statement = self.database.prepare(&sql)?;
        let rows = statement.query_map([], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, Option<String>>(2)?,
                r.get::<_, String>(3)?,
                r.get::<_, Option<f64>>(4)?,
                r.get::<_, f64>(5)?,
            ))
        })?;
        let mut result = Vec::new();
        for row in rows {
            let (media_id, media_type, url, status, score, progress) = row?;
            let Some(anilist_id) = url
                .as_deref()
                .and_then(|url| url.trim_end_matches('/').rsplit('/').next())
                .and_then(|id| id.parse::<i64>().ok())
            else {
                continue;
            };
            result.push(AniListSyncEntry {
                media_id,
                media_type,
                anilist_id,
                status,
                score,
                progress,
            });
        }
        Ok(result)
    }

    pub fn get_anilist_sync_entries(&self) -> Result<Vec<AniListSyncEntry>> {
        self.query_anilist_sync_entries("")
    }

    pub fn get_dirty_anilist_sync_entries(&self) -> Result<Vec<AniListSyncEntry>> {
        self.query_anilist_sync_entries("AND l.anilist_dirty = 1")
    }

    pub fn get_anilist_sync_entry(&self, media_id: i64) -> Result<Option<AniListSyncEntry>> {
        Ok(self
            .query_anilist_sync_entries(&format!("AND m.id = {media_id}"))?
            .into_iter()
            .next())
    }

    pub fn mark_anilist_synced(&self, media_id: i64) -> Result<bool> {
        Ok(self
            .database
            .execute("UPDATE library SET anilist_dirty=0 WHERE media_id=?1", [media_id])?
            > 0)
    }

    /// Insert or refresh a local anime/manga and its personal library entry.
    pub fn sync_anilist_entry(&self, entry: &crate::anilist::AniListEntry) -> Result<()> {
        let linked_id = match entry.media_type.as_str() {
            "anime" => self.database.query_row("SELECT media_id FROM anime WHERE anilist_url=?1", [&entry.anilist_url], |r| r.get::<_, i64>(0)).optional()?,
            "manga" => self.database.query_row("SELECT media_id FROM manga WHERE anilist_url=?1", [&entry.anilist_url], |r| r.get::<_, i64>(0)).optional()?,
            _ => None,
        };
        let by_title = if linked_id.is_none() {
            self.database.query_row("SELECT id FROM media WHERE type=?1 AND title=?2 COLLATE NOCASE", params![entry.media_type, entry.title], |r| r.get::<_, i64>(0)).optional()?
        } else { None };
        let media_id = if let Some(id) = linked_id.or(by_title) {
            self.database.execute("UPDATE media SET title=?1, release_year=COALESCE(?2, release_year), cover_url=COALESCE(?3, cover_url) WHERE id=?4", params![entry.title, entry.year, entry.cover_url, id])?;
            id
        } else {
            self.add_media(&entry.media_type, &entry.title, None, entry.year, entry.cover_url.as_deref())?
        };

        match entry.media_type.as_str() {
            "anime" => {
                let episodes = entry.total.map(|n| n as i64);
                let updated = self.database.execute("UPDATE anime SET total_episodes=COALESCE(?1,total_episodes), anilist_url=?2 WHERE media_id=?3", params![episodes, entry.anilist_url, media_id])? > 0;
                if !updated { self.database.execute("INSERT INTO anime(media_id,total_episodes,anilist_url) VALUES (?1,?2,?3)", params![media_id, episodes, entry.anilist_url])?; }
            }
            "manga" => {
                let updated = self.database.execute("UPDATE manga SET total_chapters=COALESCE(?1,total_chapters), anilist_url=?2 WHERE media_id=?3", params![entry.total, entry.anilist_url, media_id])? > 0;
                if !updated { self.database.execute("INSERT INTO manga(media_id,total_chapters,anilist_url) VALUES (?1,?2,?3)", params![media_id, entry.total, entry.anilist_url])?; }
            }
            _ => return Ok(()),
        }
        let library_id = if self.is_in_library(media_id)? {
            self.database.query_row("SELECT id FROM library WHERE media_id=?1", [media_id], |r| r.get::<_, i64>(0))?
        } else { self.add_to_library(media_id)? };
        self.update_status(library_id, &entry.status)?;
        self.update_score(library_id, entry.score)?;
        let (_, old_total, old_unit) = self.get_progress(library_id)?.unwrap_or((0.0, None, None));
        self.update_progress(library_id, entry.progress, entry.total.or(old_total), old_unit.as_deref().unwrap_or(if entry.media_type == "anime" { "episodes" } else { "chapters" }))?;
        self.mark_anilist_synced(media_id)?;
        Ok(())
    }

    pub fn get_media(
        &self,
        media_id: i64,
    ) -> Result<Option<(String, String, Option<String>, Option<i32>, Option<String>)>> {
        self.database
            .query_row(
                "SELECT type, title, description, release_year, cover_url FROM media WHERE id=?1",
                [media_id],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?, row.get(4)?)),
            )
            .optional()
    }

    pub fn get_media_by_type(&self, media_type: &str) -> Result<Vec<(i64, String, Option<i32>)>> {
        let mut statement = self
            .database
            .prepare("SELECT id, title, release_year FROM media WHERE type = ?1 ORDER BY title COLLATE NOCASE")?;
        statement
            .query_map([media_type], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?
            .collect()
    }

    pub fn search_media(&self, query: &str) -> Result<Vec<(i64, String, String, Option<i32>)>> {
        let pattern = format!("%{query}%");
        let mut statement = self.database.prepare(
            "SELECT id, type, title, release_year FROM media WHERE title LIKE ?1 COLLATE NOCASE ORDER BY title COLLATE NOCASE",
        )?;
        statement
            .query_map([pattern], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)))?
            .collect()
    }

    // =============================================================
    // Media-specific information

    pub fn add_anime(
        &self,
        media_id: i64,
        total_episodes: Option<i64>,
        episode_duration: Option<i64>,
        season: Option<&str>,
        anilist_url: Option<&str>,
    ) -> Result<()> {
        self.database.execute("INSERT INTO anime (media_id, total_episodes, episode_duration, season, anilist_url) VALUES (?1, ?2, ?3, ?4, ?5)", params![media_id, total_episodes, episode_duration, season, anilist_url])?;
        Ok(())
    }
    pub fn update_anime(
        &self,
        media_id: i64,
        total_episodes: Option<i64>,
        episode_duration: Option<i64>,
        season: Option<&str>,
        anilist_url: Option<&str>,
    ) -> Result<bool> {
        let updated = self.database.execute(
            "UPDATE anime SET total_episodes=?1, episode_duration=?2, season=?3, anilist_url=?4 WHERE media_id=?5",
            params![total_episodes, episode_duration, season, anilist_url, media_id],
        )? > 0;
        if updated && anilist_url.is_some() {
            let _ = self.database.execute("UPDATE library SET anilist_dirty=1 WHERE media_id=?1", [media_id]);
        }
        Ok(updated)
    }
    pub fn get_anime(
        &self,
        media_id: i64,
    ) -> Result<Option<(Option<i64>, Option<i64>, Option<String>, Option<String>)>> {
        self.database
            .query_row(
                "SELECT total_episodes, episode_duration, season, anilist_url FROM anime WHERE media_id=?1",
                [media_id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )
            .optional()
    }
    pub fn delete_anime(&self, media_id: i64) -> Result<bool> {
        Ok(self
            .database
            .execute("DELETE FROM anime WHERE media_id=?1", [media_id])?
            > 0)
    }

    pub fn add_manga(
        &self,
        media_id: i64,
        total_chapters: Option<f64>,
        total_volumes: Option<i64>,
        publication_status: Option<&str>,
        anilist_url: Option<&str>,
    ) -> Result<()> {
        self.database.execute("INSERT INTO manga (media_id, total_chapters, total_volumes, publication_status, anilist_url) VALUES (?1, ?2, ?3, ?4, ?5)", params![media_id, total_chapters, total_volumes, publication_status, anilist_url])?;
        Ok(())
    }
    pub fn update_manga(
        &self,
        media_id: i64,
        total_chapters: Option<f64>,
        total_volumes: Option<i64>,
        publication_status: Option<&str>,
        anilist_url: Option<&str>,
    ) -> Result<bool> {
        let updated = self.database.execute("UPDATE manga SET total_chapters=?1, total_volumes=?2, publication_status=?3, anilist_url=?4 WHERE media_id=?5", params![total_chapters, total_volumes, publication_status, anilist_url, media_id])? > 0;
        if updated && anilist_url.is_some() {
            let _ = self.database.execute("UPDATE library SET anilist_dirty=1 WHERE media_id=?1", [media_id]);
        }
        Ok(updated)
    }
    pub fn get_manga(
        &self,
        media_id: i64,
    ) -> Result<Option<(Option<f64>, Option<i64>, Option<String>, Option<String>)>> {
        self.database.query_row("SELECT total_chapters, total_volumes, publication_status, anilist_url FROM manga WHERE media_id=?1", [media_id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))).optional()
    }
    pub fn delete_manga(&self, media_id: i64) -> Result<bool> {
        Ok(self
            .database
            .execute("DELETE FROM manga WHERE media_id=?1", [media_id])?
            > 0)
    }

    pub fn add_novel(
        &self,
        media_id: i64,
        novel_format: Option<&str>,
        total_chapters: Option<f64>,
        total_volumes: Option<i64>,
        total_pages: Option<i64>,
    ) -> Result<()> {
        self.database.execute("INSERT INTO novel (media_id, novel_format, total_chapters, total_volumes, total_pages) VALUES (?1, ?2, ?3, ?4, ?5)", params![media_id, novel_format, total_chapters, total_volumes, total_pages])?;
        Ok(())
    }
    pub fn update_novel(
        &self,
        media_id: i64,
        novel_format: Option<&str>,
        total_chapters: Option<f64>,
        total_volumes: Option<i64>,
        total_pages: Option<i64>,
    ) -> Result<bool> {
        Ok(self.database.execute("UPDATE novel SET novel_format=?1, total_chapters=?2, total_volumes=?3, total_pages=?4 WHERE media_id=?5", params![novel_format, total_chapters, total_volumes, total_pages, media_id])? > 0)
    }
    pub fn get_novel(
        &self,
        media_id: i64,
    ) -> Result<Option<(Option<String>, Option<f64>, Option<i64>, Option<i64>)>> {
        self.database.query_row("SELECT novel_format, total_chapters, total_volumes, total_pages FROM novel WHERE media_id=?1", [media_id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))).optional()
    }
    pub fn delete_novel(&self, media_id: i64) -> Result<bool> {
        Ok(self
            .database
            .execute("DELETE FROM novel WHERE media_id=?1", [media_id])?
            > 0)
    }

    pub fn add_game(
        &self,
        media_id: i64,
        developer: Option<&str>,
        platform: Option<&str>,
        game_mode: Option<&str>,
    ) -> Result<()> {
        self.database.execute(
            "INSERT INTO game (media_id, developer, platform, game_mode) VALUES (?1, ?2, ?3, ?4)",
            params![media_id, developer, platform, game_mode],
        )?;
        Ok(())
    }
    pub fn update_game(
        &self,
        media_id: i64,
        developer: Option<&str>,
        platform: Option<&str>,
        game_mode: Option<&str>,
    ) -> Result<bool> {
        Ok(self.database.execute(
            "UPDATE game SET developer=?1, platform=?2, game_mode=?3 WHERE media_id=?4",
            params![developer, platform, game_mode, media_id],
        )? > 0)
    }
    pub fn get_game(
        &self,
        media_id: i64,
    ) -> Result<Option<(Option<String>, Option<String>, Option<String>)>> {
        self.database
            .query_row(
                "SELECT developer, platform, game_mode FROM game WHERE media_id=?1",
                [media_id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()
    }
    pub fn delete_game(&self, media_id: i64) -> Result<bool> {
        Ok(self
            .database
            .execute("DELETE FROM game WHERE media_id=?1", [media_id])?
            > 0)
    }

    // =================================================================
    // Personal library management

    pub fn add_to_library(&self, media_id: i64) -> Result<i64> {
        self.database
            .execute("INSERT INTO library (media_id, anilist_dirty) VALUES (?1, 1)", [media_id])?;
        Ok(self.database.last_insert_rowid())
    }
    pub fn remove_from_library(&self, library_id: i64) -> Result<bool> {
        Ok(self
            .database
            .execute("DELETE FROM library WHERE id=?1", [library_id])?
            > 0)
    }
    pub fn is_in_library(&self, media_id: i64) -> Result<bool> {
        self.database.query_row(
            "SELECT EXISTS(SELECT 1 FROM library WHERE media_id=?1)",
            [media_id],
            |r| r.get(0),
        )
    }
    pub fn clear_library(&self) -> Result<usize> {
        self.database.execute("DELETE FROM library", [])
    }

    pub fn get_library(&self) -> Result<Vec<LibraryItem>> {
        let mut statement = self.database.prepare("SELECT l.id, m.id, m.type, m.title, l.status, l.score, l.progress, l.total_progress, l.progress_unit, CASE WHEN l.total_progress > 0 THEN ROUND(l.progress * 100.0 / l.total_progress, 1) ELSE NULL END, l.is_favorite, l.notes FROM library l JOIN media m ON m.id=l.media_id ORDER BY l.updated_at DESC")?;
        statement
            .query_map([], Self::library_item_from_row)?
            .collect()
    }
    pub fn get_library_item(&self, library_id: i64) -> Result<Option<LibraryItem>> {
        self.database.query_row("SELECT l.id, m.id, m.type, m.title, l.status, l.score, l.progress, l.total_progress, l.progress_unit, CASE WHEN l.total_progress > 0 THEN ROUND(l.progress * 100.0 / l.total_progress, 1) ELSE NULL END, l.is_favorite, l.notes FROM library l JOIN media m ON m.id=l.media_id WHERE l.id=?1", [library_id], Self::library_item_from_row).optional()
    }
    pub fn get_library_by_media(&self, media_id: i64) -> Result<Option<LibraryItem>> {
        self.database.query_row("SELECT l.id, m.id, m.type, m.title, l.status, l.score, l.progress, l.total_progress, l.progress_unit, CASE WHEN l.total_progress > 0 THEN ROUND(l.progress * 100.0 / l.total_progress, 1) ELSE NULL END, l.is_favorite, l.notes FROM library l JOIN media m ON m.id=l.media_id WHERE l.media_id=?1", [media_id], Self::library_item_from_row).optional()
    }

    fn library_item_from_row(row: &rusqlite::Row<'_>) -> Result<LibraryItem> {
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
            is_favorite: row.get::<_, i64>(10)? != 0,
            notes: row.get(11)?,
        })
    }

    pub fn update_status(&self, library_id: i64, status: &str) -> Result<bool> {
        Ok(self.database.execute(
            "UPDATE library SET status=?1, anilist_dirty=1, updated_at=CURRENT_TIMESTAMP WHERE id=?2",
            params![status, library_id],
        )? > 0)
    }
    pub fn update_score(&self, library_id: i64, score: Option<f64>) -> Result<bool> {
        Ok(self.database.execute(
            "UPDATE library SET score=?1, anilist_dirty=1, updated_at=CURRENT_TIMESTAMP WHERE id=?2",
            params![score, library_id],
        )? > 0)
    }
    pub fn update_favorite(&self, library_id: i64, favorite: bool) -> Result<bool> {
        Ok(self.database.execute(
            "UPDATE library SET is_favorite=?1, updated_at=CURRENT_TIMESTAMP WHERE id=?2",
            params![favorite, library_id],
        )? > 0)
    }
    pub fn update_notes(&self, library_id: i64, notes: Option<&str>) -> Result<bool> {
        Ok(self.database.execute(
            "UPDATE library SET notes=?1, updated_at=CURRENT_TIMESTAMP WHERE id=?2",
            params![notes, library_id],
        )? > 0)
    }
    pub fn update_dates(
        &self,
        library_id: i64,
        start_date: Option<&str>,
        finish_date: Option<&str>,
    ) -> Result<bool> {
        Ok(self.database.execute("UPDATE library SET start_date=?1, finish_date=?2, updated_at=CURRENT_TIMESTAMP WHERE id=?3", params![start_date, finish_date, library_id])? > 0)
    }

    pub fn get_dates(&self, library_id: i64) -> Result<Option<(Option<String>, Option<String>)>> {
        self.database
            .query_row(
                "SELECT start_date, finish_date FROM library WHERE id=?1",
                [library_id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()
    }

    // ===================================================================
    // Progress tracking

    pub fn update_progress(
        &self,
        library_id: i64,
        progress: f64,
        total_progress: Option<f64>,
        progress_unit: &str,
    ) -> Result<bool> {
        Ok(self.database.execute("UPDATE library SET progress=?1, total_progress=?2, progress_unit=?3, anilist_dirty=1, updated_at=CURRENT_TIMESTAMP WHERE id=?4", params![progress.max(0.0), total_progress, progress_unit, library_id])? > 0)
    }
    pub fn increment_progress(&self, library_id: i64, amount: f64) -> Result<bool> {
        Ok(self.database.execute("UPDATE library SET progress=MAX(0, progress + ?1), anilist_dirty=1, updated_at=CURRENT_TIMESTAMP WHERE id=?2", params![amount.max(0.0), library_id])? > 0)
    }
    pub fn decrement_progress(&self, library_id: i64, amount: f64) -> Result<bool> {
        Ok(self.database.execute("UPDATE library SET progress=MAX(0, progress - ?1), anilist_dirty=1, updated_at=CURRENT_TIMESTAMP WHERE id=?2", params![amount.max(0.0), library_id])? > 0)
    }
    pub fn reset_progress(&self, library_id: i64) -> Result<bool> {
        self.update_progress(library_id, 0.0, None, "")
    }
    pub fn get_progress(
        &self,
        library_id: i64,
    ) -> Result<Option<(f64, Option<f64>, Option<String>)>> {
        self.database
            .query_row(
                "SELECT progress, total_progress, progress_unit FROM library WHERE id=?1",
                [library_id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()
    }
    pub fn update_total_progress(&self, library_id: i64, total: Option<f64>) -> Result<bool> {
        Ok(self.database.execute(
            "UPDATE library SET total_progress=?1, updated_at=CURRENT_TIMESTAMP WHERE id=?2",
            params![total, library_id],
        )? > 0)
    }
    pub fn mark_completed(&self, library_id: i64) -> Result<bool> {
        Ok(self.database.execute("UPDATE library SET progress=COALESCE(total_progress, progress), status='completed', finish_date=DATE('now'), anilist_dirty=1, updated_at=CURRENT_TIMESTAMP WHERE id=?1", [library_id])? > 0)
    }
    pub fn mark_as_planned(&self, library_id: i64) -> Result<bool> {
        self.update_status(library_id, "planned")
    }
    pub fn get_completion_percentage(&self, library_id: i64) -> Result<Option<f64>> {
        self.database.query_row("SELECT CASE WHEN total_progress > 0 THEN ROUND(progress * 100.0 / total_progress, 1) ELSE NULL END FROM library WHERE id=?1", [library_id], |r| r.get(0)).optional().map(Option::flatten)
    }

    // ======================================================================
    // Search, filter and sorting

    pub fn search_library(&self, query: &str) -> Result<Vec<LibraryItem>> {
        let pattern = format!("%{query}%");
        let mut statement = self.database.prepare("SELECT l.id, m.id, m.type, m.title, l.status, l.score, l.progress, l.total_progress, l.progress_unit, CASE WHEN l.total_progress > 0 THEN ROUND(l.progress * 100.0 / l.total_progress, 1) ELSE NULL END, l.is_favorite, l.notes FROM library l JOIN media m ON m.id=l.media_id WHERE m.title LIKE ?1 COLLATE NOCASE ORDER BY l.updated_at DESC")?;
        statement
            .query_map([pattern], Self::library_item_from_row)?
            .collect()
    }
    pub fn get_library_filtered(
        &self,
        media_type: Option<&str>,
        status: Option<&str>,
        favorites_only: bool,
    ) -> Result<Vec<LibraryItem>> {
        let mut statement = self.database.prepare("SELECT l.id, m.id, m.type, m.title, l.status, l.score, l.progress, l.total_progress, l.progress_unit, CASE WHEN l.total_progress > 0 THEN ROUND(l.progress * 100.0 / l.total_progress, 1) ELSE NULL END, l.is_favorite, l.notes FROM library l JOIN media m ON m.id=l.media_id WHERE (?1 IS NULL OR m.type=?1) AND (?2 IS NULL OR l.status=?2) AND (?3=0 OR l.is_favorite=1) ORDER BY l.updated_at DESC")?;
        statement
            .query_map(
                params![media_type, status, favorites_only],
                Self::library_item_from_row,
            )?
            .collect()
    }

    pub fn filter_library(
        &self,
        media_type: Option<&str>,
        status: Option<&str>,
        favorites_only: bool,
    ) -> Result<Vec<LibraryItem>> {
        self.get_library_filtered(media_type, status, favorites_only)
    }
    pub fn sort_library(&self, sort_by: &str, descending: bool) -> Result<Vec<LibraryItem>> {
        let column = match sort_by {
            "title" => "m.title COLLATE NOCASE",
            "score" => "l.score",
            "progress" => "l.progress",
            _ => "l.updated_at",
        };
        let direction = if descending { "DESC" } else { "ASC" };
        let sql = format!(
            "SELECT l.id, m.id, m.type, m.title, l.status, l.score, l.progress, l.total_progress, l.progress_unit, CASE WHEN l.total_progress > 0 THEN ROUND(l.progress * 100.0 / l.total_progress, 1) ELSE NULL END, l.is_favorite, l.notes FROM library l JOIN media m ON m.id=l.media_id ORDER BY {column} {direction}"
        );
        let mut statement = self.database.prepare(&sql)?;
        statement
            .query_map([], Self::library_item_from_row)?
            .collect()
    }

    // =========================================================================
    // Dashboard and statistics

    pub fn get_statistics(&self) -> Result<Statistics> {
        self.database.query_row("SELECT COUNT(*), COALESCE(SUM(status='completed'), 0), COALESCE(SUM(status='in_progress'), 0), COALESCE(SUM(is_favorite), 0), AVG(score) FROM library", [], |r| Ok(Statistics { total_count: r.get(0)?, completed_count: r.get(1)?, in_progress_count: r.get(2)?, favorite_count: r.get(3)?, average_score: r.get(4)? }))
    }
    pub fn get_total_count(&self) -> Result<i64> {
        self.database
            .query_row("SELECT COUNT(*) FROM library", [], |r| r.get(0))
    }
    pub fn get_count_by_type(&self, media_type: &str) -> Result<i64> {
        self.database.query_row(
            "SELECT COUNT(*) FROM library l JOIN media m ON m.id=l.media_id WHERE m.type=?1",
            [media_type],
            |r| r.get(0),
        )
    }
    pub fn get_count_by_status(&self, status: &str) -> Result<i64> {
        self.database.query_row(
            "SELECT COUNT(*) FROM library WHERE status=?1",
            [status],
            |r| r.get(0),
        )
    }
    pub fn get_completed_count(&self) -> Result<i64> {
        self.get_count_by_status("completed")
    }
    pub fn get_in_progress_count(&self) -> Result<i64> {
        self.get_count_by_status("in_progress")
    }
    pub fn get_favorite_count(&self) -> Result<i64> {
        self.database.query_row(
            "SELECT COUNT(*) FROM library WHERE is_favorite=1",
            [],
            |r| r.get(0),
        )
    }
    pub fn get_average_score(&self) -> Result<Option<f64>> {
        self.database
            .query_row("SELECT AVG(score) FROM library", [], |r| r.get(0))
    }
    pub fn get_recently_updated(&self, limit: usize) -> Result<Vec<LibraryItem>> {
        let mut statement = self.database.prepare("SELECT l.id, m.id, m.type, m.title, l.status, l.score, l.progress, l.total_progress, l.progress_unit, CASE WHEN l.total_progress > 0 THEN ROUND(l.progress * 100.0 / l.total_progress, 1) ELSE NULL END, l.is_favorite, l.notes FROM library l JOIN media m ON m.id=l.media_id ORDER BY l.updated_at DESC LIMIT ?1")?;
        statement
            .query_map([limit as i64], Self::library_item_from_row)?
            .collect()
    }
    pub fn get_continue_items(&self, limit: usize) -> Result<Vec<LibraryItem>> {
        let mut statement = self.database.prepare("SELECT l.id, m.id, m.type, m.title, l.status, l.score, l.progress, l.total_progress, l.progress_unit, CASE WHEN l.total_progress > 0 THEN ROUND(l.progress * 100.0 / l.total_progress, 1) ELSE NULL END, l.is_favorite, l.notes FROM library l JOIN media m ON m.id=l.media_id WHERE l.status='in_progress' ORDER BY l.updated_at DESC LIMIT ?1")?;
        statement
            .query_map([limit as i64], Self::library_item_from_row)?
            .collect()
    }

    // =========================================================================
    // Seanime extensions

    pub fn upsert_extension(&self, ext: &InstalledExtension) -> Result<()> {
        self.database.execute(
            "INSERT INTO extensions (id, name, ext_type, version, lang, language, manifest_uri, enabled, manifest_json, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, CURRENT_TIMESTAMP)
             ON CONFLICT(id) DO UPDATE SET
                name = excluded.name,
                ext_type = excluded.ext_type,
                version = excluded.version,
                lang = excluded.lang,
                language = excluded.language,
                manifest_uri = excluded.manifest_uri,
                enabled = excluded.enabled,
                manifest_json = excluded.manifest_json,
                updated_at = CURRENT_TIMESTAMP",
            params![
                ext.id,
                ext.name,
                ext.ext_type,
                ext.version,
                ext.lang,
                ext.language,
                ext.manifest_uri,
                if ext.enabled { 1 } else { 0 },
                ext.manifest_json
            ],
        )?;
        Ok(())
    }

    pub fn list_extensions(&self, ext_type: Option<&str>) -> Result<Vec<InstalledExtension>> {
        let sql = if ext_type.is_some() {
            "SELECT id, name, ext_type, version, lang, language, manifest_uri, enabled, manifest_json FROM extensions WHERE ext_type = ?1 ORDER BY name COLLATE NOCASE"
        } else {
            "SELECT id, name, ext_type, version, lang, language, manifest_uri, enabled, manifest_json FROM extensions ORDER BY ext_type, name COLLATE NOCASE"
        };
        let mut statement = self.database.prepare(sql)?;
        let mapper = |r: &rusqlite::Row<'_>| {
            Ok(InstalledExtension {
                id: r.get(0)?,
                name: r.get(1)?,
                ext_type: r.get(2)?,
                version: r.get(3)?,
                lang: r.get(4)?,
                language: r.get(5)?,
                manifest_uri: r.get(6)?,
                enabled: r.get::<_, i64>(7)? != 0,
                manifest_json: r.get(8)?,
            })
        };
        match ext_type {
            Some(kind) => statement.query_map([kind], mapper)?.collect(),
            None => statement.query_map([], mapper)?.collect(),
        }
    }

    pub fn get_extension(&self, id: &str) -> Result<Option<InstalledExtension>> {
        self.database
            .query_row(
                "SELECT id, name, ext_type, version, lang, language, manifest_uri, enabled, manifest_json FROM extensions WHERE id = ?1",
                [id],
                |r| {
                    Ok(InstalledExtension {
                        id: r.get(0)?,
                        name: r.get(1)?,
                        ext_type: r.get(2)?,
                        version: r.get(3)?,
                        lang: r.get(4)?,
                        language: r.get(5)?,
                        manifest_uri: r.get(6)?,
                        enabled: r.get::<_, i64>(7)? != 0,
                        manifest_json: r.get(8)?,
                    })
                },
            )
            .optional()
    }

    pub fn set_extension_enabled(&self, id: &str, enabled: bool) -> Result<bool> {
        Ok(self.database.execute(
            "UPDATE extensions SET enabled = ?1, updated_at = CURRENT_TIMESTAMP WHERE id = ?2",
            params![if enabled { 1 } else { 0 }, id],
        )? > 0)
    }

    pub fn delete_extension(&self, id: &str) -> Result<bool> {
        Ok(self
            .database
            .execute("DELETE FROM extensions WHERE id = ?1", [id])?
            > 0)
    }

    pub fn set_extension_preference(&self, extension_id: &str, key: &str, value: &str) -> Result<()> {
        self.database.execute(
            "INSERT INTO extension_preferences (extension_id, key, value) VALUES (?1, ?2, ?3)
             ON CONFLICT(extension_id, key) DO UPDATE SET value = excluded.value",
            params![extension_id, key, value],
        )?;
        Ok(())
    }

    pub fn get_extension_preferences(&self, extension_id: &str) -> Result<Vec<(String, String)>> {
        let mut statement = self.database.prepare(
            "SELECT key, value FROM extension_preferences WHERE extension_id = ?1 ORDER BY key",
        )?;
        statement
            .query_map([extension_id], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect()
    }

    pub fn set_extension_media_link(
        &self,
        media_id: i64,
        extension_id: &str,
        provider_media_id: &str,
        provider_title: Option<&str>,
    ) -> Result<()> {
        self.database.execute(
            "INSERT INTO extension_media_links (media_id, extension_id, provider_media_id, provider_title)
             VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(media_id, extension_id) DO UPDATE SET
                provider_media_id = excluded.provider_media_id,
                provider_title = excluded.provider_title",
            params![media_id, extension_id, provider_media_id, provider_title],
        )?;
        Ok(())
    }

    pub fn get_extension_media_link(
        &self,
        media_id: i64,
        extension_id: &str,
    ) -> Result<Option<ExtensionMediaLink>> {
        self.database
            .query_row(
                "SELECT media_id, extension_id, provider_media_id, provider_title FROM extension_media_links WHERE media_id = ?1 AND extension_id = ?2",
                params![media_id, extension_id],
                |r| {
                    Ok(ExtensionMediaLink {
                        media_id: r.get(0)?,
                        extension_id: r.get(1)?,
                        provider_media_id: r.get(2)?,
                        provider_title: r.get(3)?,
                    })
                },
            )
            .optional()
    }
    pub fn get_favorites(&self) -> Result<Vec<LibraryItem>> {
        self.get_library_filtered(None, None, true)
    }
    pub fn get_random_media(&self) -> Result<Option<LibraryItem>> {
        self.database.query_row("SELECT l.id, m.id, m.type, m.title, l.status, l.score, l.progress, l.total_progress, l.progress_unit, CASE WHEN l.total_progress > 0 THEN ROUND(l.progress * 100.0 / l.total_progress, 1) ELSE NULL END, l.is_favorite, l.notes FROM library l JOIN media m ON m.id=l.media_id ORDER BY RANDOM() LIMIT 1", [], Self::library_item_from_row).optional()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dirty_anilist_tracking_filters_and_clears() {
        let db = Database::init_at(":memory:");
        db.sync_anilist_entry(&crate::anilist::AniListEntry {
            media_id: 151807,
            media_type: "anime".into(),
            title: "Solo Leveling".into(),
            year: Some(2024),
            cover_url: None,
            total: Some(12.0),
            progress: 1.0,
            score: None,
            status: "in_progress".into(),
            anilist_url: "https://anilist.co/anime/151807".into(),
        })
        .unwrap();

        assert!(db.get_dirty_anilist_sync_entries().unwrap().is_empty());

        let item = db.get_library().unwrap().pop().unwrap();
        db.increment_progress(item.library_id, 1.0).unwrap();

        let dirty = db.get_dirty_anilist_sync_entries().unwrap();
        assert_eq!(dirty.len(), 1);
        assert_eq!(dirty[0].anilist_id, 151807);
        assert_eq!(dirty[0].progress, 2.0);

        assert!(db.mark_anilist_synced(item.media_id).unwrap());
        assert!(db.get_dirty_anilist_sync_entries().unwrap().is_empty());
    }
}
