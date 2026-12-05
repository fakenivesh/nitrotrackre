use rusqlite::{Connection, Result, params};

mod helper;
use crate::database::helper::init;
// ===========================
pub struct Database {
    database: Connection,
}

// ===========================
impl Database {
    // -----------------------
    pub fn init() -> Self {
        let database_init = init::init_database();
        Self {
            database: database_init,
        }
    }

    // ==============================================================
    // manage media

    // add

    // update

    // get

    // deleate

    // search

    // media_exist

    //get_media_by_type

    // =============================================================
    // Media-specific information

    // Anime

    // - add_anime()
    // update_anime()
    // get_anime()
    // delete_anime()

    // Manga

    // add_manga()
    // update_manga()
    // get_manga()
    // delete_manga()

    // Novel

    // add_novel()
    // update_novel()
    // get_novel()
    // delete_novel()

    // Game

    // add_game()
    // update_game()
    // get_game()
    // delete_game()

    // =================================================================
    // Personal library management

    //  add_to_library()	Add media to your library
    //  remove_from_library()	Remove media from your library
    //  get_library()	Get your entire library
    //  get_library_item()	Get one library entry
    //  is_in_library()	Check if media is already added
    //  update_status()	Change planned, in-progress, completed, etc.
    //  update_score()	Set personal rating
    //  update_favorite()	Favorite or unfavorite
    //  update_notes()	Add or edit personal notes
    //  update_dates()	Change start and finish date
    //  clear_library()	Remove all library entries

    // ===================================================================
    // Progress tracking

    // update_progress()	Set current progress
    // increment_progress()	Increase progress by a specified amount
    // decrement_progress()	Decrease progress
    // reset_progress()	Reset progress to zero
    // get_progress()	Get current progress
    // update_total_progress()	Update total episodes/chapters
    // mark_completed()	Mark media as completed
    // mark_as_planned()	Move media to planned
    // get_completion_percentage()	Calculate completion percentage

    // ======================================================================
    // Search, filter and sorting

    // search_library()	Search your personal collection
    // filter_library()	Filter by multiple conditions
    // sort_library()	Sort library entries
    // get_library_filtered()	Combine filtering, sorting, and search

    // =========================================================================
    // Dashboard and statistics

    // get_statistics()	Get overall statistics
    // get_total_count()	Total library items
    // get_count_by_type()	Count anime, manga, novels, movies, games
    // get_count_by_status()	Count by personal status
    // get_completed_count()	Total completed items
    // get_in_progress_count()	Currently active items
    // get_favorite_count()	Number of favorites
    // get_average_score()	Average personal rating
    // get_recently_updated()	Recently modified entries
    // get_continue_items()	Items to continue
    // get_favorites()	Get favorite media
    // get_random_media()	Get a random media recommendation

    // =========================================================================
    // etc

    //
}
