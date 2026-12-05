use rusqlite::{Connection, Result, params};

struct add {
    database: Connection,
}

impl add {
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
}
