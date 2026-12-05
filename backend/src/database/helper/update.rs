use rusqlite::{Connection, Result, params};

struct update {
    database: Connection,
}

impl update {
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
}
