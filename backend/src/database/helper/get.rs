use rusqlite::{Connection, Result, params};

struct get {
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

impl get {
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
