pub mod database;
pub mod extensions;
pub mod image_cache;
pub mod anilist;
// ===========================

pub struct Backend {
    pub database: database::Database,
    pub image_cache: image_cache::ImageCache,
}
// ===========================

pub fn init() -> Backend {
    Backend {
        database: database::Database::init(),
        image_cache: image_cache::ImageCache,
    }
}
