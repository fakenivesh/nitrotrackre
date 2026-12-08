use std::{
    collections::{HashMap, HashSet},
    io,
    path::PathBuf,
    sync::mpsc::{self, Receiver, Sender, TryRecvError},
    time::Duration,
};

use backend::{Backend, database::LibraryItem};

#[path = "extensions_ui.rs"]
mod extensions_ui;
#[path = "manga_reader.rs"]
mod manga_reader;
#[path = "theme.rs"]
mod theme;
use crossterm::{
    event::{self, Event, KeyCode, KeyEvent, KeyModifiers},
    execute,
    terminal::{
        EnterAlternateScreen, LeaveAlternateScreen, disable_raw_mode, enable_raw_mode, window_size,
    },
};
use ratatui::{
    Terminal,
    backend::CrosstermBackend,
    layout::{Constraint, Direction, Layout, Rect},
    style::{Modifier, Style},
    text::{Line, Span},
    widgets::{
        Block, Borders, Cell, Clear, Gauge, List, ListItem, ListState, Paragraph, Row, Table,
        TableState, Tabs, Wrap,
    },
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum View {
    Dashboard,
    Catalog,
}

#[derive(Clone)]
enum Prompt {
    Search,
    AniListSync,
    AniListClientId,
    AniListToken,
    AddType,
    AddTitle(String),
    AddYear { media_type: String, title: String },
    Rename { media_id: i64 },
    Cover { media_id: i64 },
    Metadata { media_id: i64, media_type: String },
    ClearLibrary,
    Progress,
    Total,
    Score,
    Notes,
    Dates,
}

struct App {
    backend: Backend,
    view: View,
    selected: usize,
    dashboard_continue: Vec<LibraryItem>,
    dashboard_continue_idx: usize,
    prompt: Option<Prompt>,
    input: String,
    query: Option<String>,
    search_backup: Option<String>,
    catalog_type: Option<String>,
    message: String,
    catalog: Vec<(i64, String, String, Option<i32>)>,
    catalog_availability: Option<bool>,
    catalog_descending: bool,
    catalog_sort_by: String,
    catalog_status_filter: Option<String>,
    catalog_favorites_only: bool,
    library: Vec<LibraryItem>,
    rendered_cover: Option<(i64, String, PathBuf, Rect)>,
    rendered_manga_state: Option<(Rect, u64, bool)>,
    cover_fetch_tx: Sender<CoverFetchResult>,
    cover_fetch_rx: Receiver<CoverFetchResult>,
    pending_covers: HashSet<String>,
    failed_covers: HashMap<String, String>,
    anilist_push_tx: Sender<AniListPushEvent>,
    anilist_push_rx: Receiver<AniListPushEvent>,
    anilist_push_running: bool,
    ext_ui: extensions_ui::ExtensionsUi,
    theme_index: usize,
    theme: theme::Theme,
    show_help: bool,
    tick: usize,
}

enum AniListPushEvent {
    EntrySynced {
        media_id: i64,
        done: usize,
        total: usize,
    },
    Finished {
        synced: usize,
        total: usize,
        first_error: Option<String>,
    },
}

struct CoverFetchResult {
    media_id: i64,
    url: String,
    result: io::Result<PathBuf>,
}

pub fn run() -> io::Result<()> {
    enable_raw_mode()?;
    let mut stdout = io::stdout();
    execute!(stdout, EnterAlternateScreen)?;
    let mut terminal = Terminal::new(CrosstermBackend::new(stdout))?;
    let result = app_loop(&mut terminal);
    manga_reader::kitty_delete_strip_image();
    clear_kitty_cover();
    disable_raw_mode()?;
    execute!(terminal.backend_mut(), LeaveAlternateScreen)?;
    terminal.show_cursor()?;
    result
}

fn app_loop(terminal: &mut Terminal<CrosstermBackend<io::Stdout>>) -> io::Result<()> {
    let (cover_fetch_tx, cover_fetch_rx) = mpsc::channel();
    let (anilist_push_tx, anilist_push_rx) = mpsc::channel();
    let backend = backend::init();
    let (theme_index, theme) = theme::pick_startup_theme(&backend.database);
    let mut app = App {
        backend,
        view: View::Dashboard,
        selected: 0,
        dashboard_continue: Vec::new(),
        dashboard_continue_idx: 0,
        prompt: None,
        input: String::new(),
        query: None,
        search_backup: None,
        catalog_type: None,
        message: format!("Ready · Theme: {} (\\ to switch, ? for help)", theme.name),
        catalog: Vec::new(),
        catalog_availability: None,
        catalog_descending: false,
        catalog_sort_by: "updated".into(),
        catalog_status_filter: None,
        catalog_favorites_only: false,
        library: Vec::new(),
        rendered_cover: None,
        rendered_manga_state: None,
        cover_fetch_tx,
        cover_fetch_rx,
        pending_covers: HashSet::new(),
        failed_covers: HashMap::new(),
        anilist_push_tx,
        anilist_push_rx,
        anilist_push_running: false,
        ext_ui: extensions_ui::ExtensionsUi::new(),
        theme_index,
        theme,
        show_help: false,
        tick: 0,
    };
    loop {
        app.tick = app.tick.wrapping_add(1);
        app.refresh();
        poll_cover_fetches(&mut app);
        poll_anilist_pushes(&mut app);
        if let Some(msg) = app.ext_ui.poll(&app.backend) {
            app.message = msg;
        }
        terminal.draw(|frame| draw(frame, &app))?;
        render_selected_cover(&mut app, terminal)?;
        render_active_manga_page(&mut app, terminal)?;
        if event::poll(Duration::from_millis(200))? {
            if let Event::Key(key) = event::read()? {
                if handle_key(&mut app, key) {
                    return Ok(());
                }
                // Drain any queued key repeats (e.g. holding j/k) before redrawing.
                while event::poll(Duration::ZERO)? {
                    if let Event::Key(next_key) = event::read()? {
                        if handle_key(&mut app, next_key) {
                            return Ok(());
                        }
                    }
                }
            }
        }
    }
}

impl App {
    fn refresh(&mut self) {
        if self.view == View::Dashboard {
            self.dashboard_continue = self.backend.database.get_continue_items(8).unwrap_or_default();
            self.dashboard_continue_idx = self
                .dashboard_continue_idx
                .min(self.dashboard_continue.len().saturating_sub(1));
        } else {
            self.library = self.backend.database.get_library().unwrap_or_default();
            let library_by_id: HashMap<_, _> = self
                .library
                .iter()
                .map(|item| (item.media_id, item))
                .collect();
            let recent_rank: HashMap<_, _> = self
                .library
                .iter()
                .enumerate()
                .map(|(rank, item)| (item.media_id, rank))
                .collect();
            self.catalog = if let Some(query) = self.query.as_deref() {
                let matches = self
                    .backend
                    .database
                    .search_media(query)
                    .unwrap_or_default();
                matches
                    .into_iter()
                    .filter_map(|(id, kind, title, year)| {
                        if self
                            .catalog_type
                            .as_deref()
                            .is_none_or(|filter| filter == kind)
                        {
                            Some((id, kind, title, year))
                        } else {
                            None
                        }
                    })
                    .collect()
            } else if let Some(kind) = self.catalog_type.as_deref() {
                self.backend
                    .database
                    .get_media_by_type(kind)
                    .unwrap_or_default()
                    .into_iter()
                    .map(|(id, title, year)| (id, kind.to_owned(), title, year))
                    .collect()
            } else {
                ["anime", "manga", "novel", "movie", "game"]
                    .into_iter()
                    .flat_map(|kind| {
                        self.backend
                            .database
                            .get_media_by_type(kind)
                            .unwrap_or_default()
                            .into_iter()
                            .map(move |(id, title, year)| (id, kind.to_owned(), title, year))
                    })
                    .collect()
            };
            if let Some(in_library) = self.catalog_availability {
                self.catalog
                    .retain(|(id, _, _, _)| library_by_id.contains_key(id) == in_library);
            }
            if let Some(status) = self.catalog_status_filter.as_deref() {
                self.catalog.retain(|(id, _, _, _)| {
                    library_by_id
                        .get(id)
                        .is_some_and(|item| item.status == status)
                });
            }
            if self.catalog_favorites_only {
                self.catalog.retain(|(id, _, _, _)| {
                    library_by_id.get(id).is_some_and(|item| item.is_favorite)
                });
            }
            match self.catalog_sort_by.as_str() {
                "title" => self
                    .catalog
                    .sort_by_key(|(_, _, title, _)| title.to_lowercase()),
                "year" => self.catalog.sort_by_key(|(_, _, _, year)| year.unwrap_or(i32::MIN)),
                "score" => self.catalog.sort_by(|(left_id, _, _, _), (right_id, _, _, _)| {
                    library_by_id
                        .get(left_id)
                        .and_then(|item| item.score)
                        .partial_cmp(&library_by_id.get(right_id).and_then(|item| item.score))
                        .unwrap_or(std::cmp::Ordering::Equal)
                }),
                "progress" => self.catalog.sort_by(|(left_id, _, _, _), (right_id, _, _, _)| {
                    library_by_id
                        .get(left_id)
                        .map(|item| item.progress)
                        .partial_cmp(&library_by_id.get(right_id).map(|item| item.progress))
                        .unwrap_or(std::cmp::Ordering::Equal)
                }),
                _ => self
                    .catalog
                    .sort_by_key(|(id, _, _, _)| recent_rank.get(id).copied().unwrap_or(usize::MAX)),
            }
            if self.catalog_descending {
                self.catalog.reverse();
            }
        }
        let len = self.current_len();
        self.selected = self.selected.min(len.saturating_sub(1));
    }

    fn current_len(&self) -> usize {
        match self.view {
            View::Catalog => self.catalog.len(),
            View::Dashboard => 0,
        }
    }

    fn selected_library(&self) -> Option<LibraryItem> {
        let (media_id, _, _) = self.selected_catalog()?;
        self.library
            .iter()
            .find(|item| item.media_id == media_id)
            .cloned()
    }
    fn selected_catalog(&self) -> Option<(i64, String, String)> {
        self.catalog
            .get(self.selected)
            .map(|(id, kind, title, _)| (*id, kind.clone(), title.clone()))
    }

    fn prompt(&mut self, prompt: Prompt) {
        self.input.clear();
        self.prompt = Some(prompt);
    }

    fn submit_prompt(&mut self) {
        let input = self.input.trim().to_owned();
        let Some(prompt) = self.prompt.take() else {
            return;
        };
        match prompt {
            Prompt::Search => {
                self.query = (!input.is_empty()).then_some(input);
                self.selected = 0;
                self.message = self
                    .query
                    .as_ref()
                    .map_or("Search cleared".into(), |q| format!("Search: {q}"));
            }
            Prompt::AddType => {
                let media_type = input.to_lowercase();
                if ["anime", "manga", "novel", "movie", "game"].contains(&media_type.as_str()) {
                    self.prompt(Prompt::AddTitle(media_type));
                } else {
                    self.message = "Type must be anime, manga, novel, movie, or game".into();
                }
            }
            Prompt::AniListSync => {
                if let Err(error) = backend::anilist::validate_username(&input) {
                    self.message = error.to_string();
                    return;
                }
                match backend::anilist::fetch_user_list(&input) {
                    Ok(entries) => {
                        let count = entries.len();
                        let result = entries.iter().try_for_each(|entry| self.backend.database.sync_anilist_entry(entry));
                        self.message = match result {
                            Ok(()) => format!("Imported {count} anime/manga entries from AniList user {input}"),
                            Err(error) => format!("AniList import stopped after a database error: {error}"),
                        };
                    }
                    Err(error) => self.message = error,
                }
            }
            Prompt::AniListClientId => {
                if input.is_empty() || !input.chars().all(|ch| ch.is_ascii_digit()) {
                    self.message = "AniList client ID must contain digits only".into();
                    return;
                }
                match self.backend.database.set_setting("anilist_client_id", &input) {
                    Ok(()) => self.message = format!("Open {} and approve access; then press T to save the token", backend::anilist::authorization_url(&input)),
                    Err(error) => self.message = format!("Could not save AniList client ID: {error}"),
                }
            }
            Prompt::AniListToken => {
                let Some(token) = backend::anilist::normalize_token(&input) else {
                    self.message = "Access token cannot be empty".into();
                    return;
                };
                self.message = match self.backend.database.set_setting("anilist_access_token", &token) {
                    Ok(()) => "AniList access token saved locally".into(),
                    Err(error) => format!("Could not save AniList access token: {error}"),
                };
            }
            Prompt::AddTitle(media_type) => {
                if input.is_empty() {
                    self.message = "Title cannot be empty".into();
                } else {
                    self.prompt(Prompt::AddYear {
                        media_type,
                        title: input,
                    });
                }
            }
            Prompt::AddYear { media_type, title } => {
                let year = if input.is_empty() {
                    None
                } else {
                    input.parse::<i32>().ok()
                };
                if !input.is_empty() && year.is_none() {
                    self.message = "Year must be a number".into();
                    return;
                }
                match self.create_media(&media_type, &title, year) {
                    Ok(id) => match self.backend.database.add_to_library(id) {
                        Ok(_) => {
                            self.message = format!("Added {title} to your library");
                            self.prompt(Prompt::Cover { media_id: id });
                        }
                        Err(err) => {
                            self.message = format!("Media saved, but library add failed: {err}")
                        }
                    },
                    Err(err) => self.message = format!("Could not add media: {err}"),
                }
            }
            Prompt::Rename { media_id } => {
                if input.is_empty() {
                    self.message = "Title cannot be empty".into();
                    return;
                }
                match self.backend.database.get_media(media_id) {
                    Ok(Some((kind, _, description, year, cover))) => {
                        self.message = match self.backend.database.update_media(
                            media_id,
                            &kind,
                            &input,
                            description.as_deref(),
                            year,
                            cover.as_deref(),
                        ) {
                            Ok(true) => format!("Renamed media to {input}"),
                            Ok(false) => "Media not found".into(),
                            Err(error) => error.to_string(),
                        };
                    }
                    Ok(None) => self.message = "Media not found".into(),
                    Err(error) => self.message = error.to_string(),
                }
            }
            Prompt::Cover { media_id } => {
                let current = self.backend.database.get_media(media_id);
                self.message = match current {
                    Ok(Some((kind, title, description, year, cover))) => {
                        let cover = if input.is_empty() {
                            cover
                        } else {
                            Some(input.clone())
                        };
                        match self.backend.database.update_media(
                            media_id,
                            &kind,
                            &title,
                            description.as_deref(),
                            year,
                            cover.as_deref(),
                        ) {
                            Ok(true) => {
                                if input.is_empty() {
                                    "Cover unchanged".into()
                                } else {
                                    "Cover photo saved".into()
                                }
                            }
                            Ok(false) => "Media not found".into(),
                            Err(error) => error.to_string(),
                        }
                    }
                    Ok(None) => "Media not found".into(),
                    Err(error) => error.to_string(),
                };
            }
            Prompt::Metadata {
                media_id,
                media_type,
            } => {
                self.message = self.update_metadata(media_id, &media_type, &input);
            }
            Prompt::ClearLibrary => {
                if input == "CLEAR" {
                    self.message = match self.backend.database.clear_library() {
                        Ok(count) => format!("Removed {count} library items"),
                        Err(error) => error.to_string(),
                    };
                    self.selected = 0;
                } else {
                    self.message = "Collection clear cancelled; enter CLEAR to confirm".into();
                }
            }
            Prompt::Progress => self.with_selected_library(|db, item| {
                let progress = input
                    .parse::<f64>()
                    .map_err(|_| "Enter a number".to_owned())?;
                let (old, total, unit) = db
                    .get_progress(item.library_id)
                    .map_err(|e| e.to_string())?
                    .unwrap_or((0.0, None, None));
                db.update_progress(
                    item.library_id,
                    progress,
                    total,
                    unit.as_deref().unwrap_or(""),
                )
                .map_err(|e| e.to_string())?;
                Ok(format!("Progress set to {} (was {})", progress, old))
            }),
            Prompt::Total => self.with_selected_library(|db, item| {
                let total = if input.is_empty() {
                    None
                } else {
                    Some(
                        input
                            .parse::<f64>()
                            .map_err(|_| "Enter a number or leave empty".to_owned())?,
                    )
                };
                db.update_total_progress(item.library_id, total)
                    .map_err(|e| e.to_string())?;
                Ok("Total progress updated".into())
            }),
            Prompt::Score => self.with_selected_library(|db, item| {
                let score = if input.is_empty() {
                    None
                } else {
                    Some(
                        input
                            .parse::<f64>()
                            .map_err(|_| "Enter a score from 0 to 10".to_owned())?,
                    )
                };
                db.update_score(item.library_id, score)
                    .map_err(|e| e.to_string())?;
                Ok("Score updated".into())
            }),
            Prompt::Notes => self.with_selected_library(|db, item| {
                db.update_notes(
                    item.library_id,
                    (!input.is_empty()).then_some(input.as_str()),
                )
                .map_err(|e| e.to_string())?;
                Ok("Notes updated".into())
            }),
            Prompt::Dates => self.with_selected_library(|db, item| {
                let (start, finish) = input.split_once(',').unwrap_or((&input, ""));
                db.update_dates(item.library_id, nonempty(start), nonempty(finish))
                    .map_err(|e| e.to_string())?;
                Ok("Dates updated (use YYYY-MM-DD,YYYY-MM-DD)".into())
            }),
        }
    }

    fn update_metadata(&self, media_id: i64, media_type: &str, input: &str) -> String {
        let fields: Vec<_> = input.splitn(5, ',').map(str::trim).collect();
        let optional = |index: usize| fields.get(index).filter(|value| !value.is_empty()).copied();
        let db = &self.backend.database;
        let result = match media_type {
            "anime" => {
                let episodes = match optional(0).map(str::parse::<i64>).transpose() {
                    Ok(value) => value,
                    Err(_) => return "Episodes must be a number".into(),
                };
                let duration = match optional(1).map(str::parse::<i64>).transpose() {
                    Ok(value) => value,
                    Err(_) => return "Episode duration must be a number".into(),
                };
                let season = optional(2);
                let anilist_url = optional(3);
                db.update_anime(media_id, episodes, duration, season, anilist_url)
                    .and_then(|updated| {
                        if updated {
                            Ok(())
                        } else {
                            db.add_anime(media_id, episodes, duration, season, anilist_url)
                        }
                    })
            }
            "manga" => {
                let chapters = match optional(0).map(str::parse::<f64>).transpose() {
                    Ok(value) => value,
                    Err(_) => return "Chapters must be a number".into(),
                };
                let volumes = match optional(1).map(str::parse::<i64>).transpose() {
                    Ok(value) => value,
                    Err(_) => return "Volumes must be a number".into(),
                };
                let status = optional(2);
                let anilist_url = optional(3);
                db.update_manga(media_id, chapters, volumes, status, anilist_url)
                    .and_then(|updated| {
                        if updated {
                            Ok(())
                        } else {
                            db.add_manga(media_id, chapters, volumes, status, anilist_url)
                        }
                    })
            }
            "novel" => {
                let format = optional(0);
                let chapters = match optional(1).map(str::parse::<f64>).transpose() {
                    Ok(value) => value,
                    Err(_) => return "Chapters must be a number".into(),
                };
                let volumes = match optional(2).map(str::parse::<i64>).transpose() {
                    Ok(value) => value,
                    Err(_) => return "Volumes must be a number".into(),
                };
                let pages = match optional(3).map(str::parse::<i64>).transpose() {
                    Ok(value) => value,
                    Err(_) => return "Pages must be a number".into(),
                };
                db.update_novel(media_id, format, chapters, volumes, pages)
                    .and_then(|updated| {
                        if updated {
                            Ok(())
                        } else {
                            db.add_novel(media_id, format, chapters, volumes, pages)
                        }
                    })
            }
            "game" => {
                let developer = optional(0);
                let platform = optional(1);
                let mode = optional(2);
                db.update_game(media_id, developer, platform, mode)
                    .and_then(|updated| {
                        if updated {
                            Ok(())
                        } else {
                            db.add_game(media_id, developer, platform, mode)
                        }
                    })
            }
            _ => return "This media type has no extra fields".into(),
        };
        result
            .map(|_| "Media details saved".into())
            .unwrap_or_else(|error| error.to_string())
    }

    fn create_media(
        &self,
        media_type: &str,
        title: &str,
        year: Option<i32>,
    ) -> Result<i64, String> {
        let id = self
            .backend
            .database
            .add_media(media_type, title, None, year, None)
            .map_err(|e| e.to_string())?;
        match media_type {
            "anime" => self.backend.database.add_anime(id, None, None, None, None),
            "manga" => self.backend.database.add_manga(id, None, None, None, None),
            "novel" => self.backend.database.add_novel(id, None, None, None, None),
            "game" => self.backend.database.add_game(id, None, None, None),
            _ => Ok(()),
        }
        .map_err(|e| e.to_string())?;
        Ok(id)
    }

    fn with_selected_library(
        &mut self,
        action: impl FnOnce(&backend::database::Database, &LibraryItem) -> Result<String, String>,
    ) {
        let Some(item) = self.selected_library() else {
            self.message = "Select an item in the collection first".into();
            return;
        };
        self.message = match action(&self.backend.database, &item) {
            Ok(message) => message,
            Err(error) => error,
        };
    }
}

fn active_tab(app: &App) -> usize {
    match app.view {
        View::Dashboard => 0,
        View::Catalog => match app.catalog_type.as_deref() {
            None => 1,
            Some("anime") => 2,
            Some("manga") => 3,
            Some("novel") => 4,
            Some("movie") => 5,
            Some("game") => 6,
            Some(_) => 1,
        },
    }
}

fn activate_tab(app: &mut App, tab: usize) {
    let old_view = app.view;
    let old_catalog_type = app.catalog_type.clone();
    match tab {
        0 => app.view = View::Dashboard,
        1 => {
            app.view = View::Catalog;
            app.catalog_type = None;
        }
        2..=6 => {
            app.view = View::Catalog;
            app.catalog_type = Some(["anime", "manga", "novel", "movie", "game"][tab - 2].into());
        }
        _ => return,
    }
    if app.view != old_view || app.catalog_type != old_catalog_type {
        app.selected = 0;
    }
}

fn handle_key(app: &mut App, key: KeyEvent) -> bool {
    if app.ext_ui.is_open() {
        if app.ext_ui.is_reader_open() && key.code == KeyCode::Char('r') {
            app.rendered_manga_state = None;
            clear_kitty_cover();
            manga_reader::kitty_delete_strip_image();
            app.message = "Redrew page".into();
            return false;
        }
        if let Some(msg) = app.ext_ui.handle_key(&app.backend, key) {
            app.message = msg;
        }
        return false;
    }
    if app.show_help {
        match key.code {
            KeyCode::Esc | KeyCode::Char('q') | KeyCode::Char('?') => app.show_help = false,
            _ => {}
        }
        return false;
    }
    if let Some(prompt_kind) = app.prompt.clone() {
        match key.code {
            KeyCode::Esc => {
                if matches!(prompt_kind, Prompt::Search) {
                    app.query = app.search_backup.take();
                    app.selected = 0;
                }
                app.prompt = None;
                app.message = "Cancelled".into();
            }
            KeyCode::Enter => {
                app.search_backup = None;
                app.submit_prompt();
            }
            KeyCode::Backspace => {
                app.input.pop();
                if matches!(prompt_kind, Prompt::Search) {
                    let q = app.input.trim().to_owned();
                    app.query = (!q.is_empty()).then_some(q);
                    app.selected = 0;
                }
            }
            KeyCode::Char(ch) => {
                app.input.push(ch);
                if matches!(prompt_kind, Prompt::Search) {
                    let q = app.input.trim().to_owned();
                    app.query = (!q.is_empty()).then_some(q);
                    app.selected = 0;
                }
            }
            _ => {}
        }
        return false;
    }
    match key.code {
        KeyCode::Char('q') | KeyCode::Esc => return true,
        KeyCode::Char('?') => app.show_help = !app.show_help,
        KeyCode::Char('\\') => {
            let (idx, theme) = theme::next_theme(&app.backend.database, app.theme_index);
            app.theme_index = idx;
            app.theme = theme;
            app.message = format!("Theme: {}", theme.name);
        }
        KeyCode::Char('1') => activate_tab(app, 0),
        KeyCode::Char('2') => activate_tab(app, 1),
        KeyCode::Char('3') => activate_tab(app, 2),
        KeyCode::Char('4') => activate_tab(app, 3),
        KeyCode::Char('5') => activate_tab(app, 4),
        KeyCode::Char('6') => activate_tab(app, 5),
        KeyCode::Char('7') => activate_tab(app, 6),
        KeyCode::Tab => activate_tab(app, (active_tab(app) + 1) % 7),
        KeyCode::Down | KeyCode::Char('j') => {
            if app.view == View::Dashboard {
                app.dashboard_continue_idx = (app.dashboard_continue_idx + 1)
                    .min(app.dashboard_continue.len().saturating_sub(1));
            } else {
                app.selected = (app.selected + 1).min(app.current_len().saturating_sub(1));
            }
        }
        KeyCode::Up | KeyCode::Char('k') => {
            if app.view == View::Dashboard {
                app.dashboard_continue_idx = app.dashboard_continue_idx.saturating_sub(1);
            } else {
                app.selected = app.selected.saturating_sub(1);
            }
        }
        KeyCode::PageDown => {
            if app.view == View::Catalog {
                app.selected = (app.selected + 10).min(app.current_len().saturating_sub(1));
            }
        }
        KeyCode::PageUp => {
            if app.view == View::Catalog {
                app.selected = app.selected.saturating_sub(10);
            }
        }
        KeyCode::Char('d') if key.modifiers.contains(KeyModifiers::CONTROL) && app.view == View::Catalog => {
            app.selected = (app.selected + 10).min(app.current_len().saturating_sub(1));
        }
        KeyCode::Char('u') if key.modifiers.contains(KeyModifiers::CONTROL) && app.view == View::Catalog => {
            app.selected = app.selected.saturating_sub(10);
        }
        KeyCode::Home => {
            if app.view == View::Catalog {
                app.selected = 0;
            }
        }
        KeyCode::End | KeyCode::Char('G') => {
            if app.view == View::Catalog {
                app.selected = app.current_len().saturating_sub(1);
            }
        }
        KeyCode::Char('g') if app.view == View::Catalog => {
            app.selected = 0;
        }
        KeyCode::Enter if app.view == View::Dashboard => {
            if let Some(item) = app.dashboard_continue.get(app.dashboard_continue_idx).cloned() {
                app.view = View::Catalog;
                app.catalog_type = None;
                app.query = None;
                app.catalog_availability = None;
                app.catalog_status_filter = None;
                app.catalog_favorites_only = false;
                app.refresh();
                if let Some(pos) = app.catalog.iter().position(|(id, _, _, _)| *id == item.media_id) {
                    app.selected = pos;
                }
                app.message = format!("Jumped to {}", item.title);
            }
        }
        KeyCode::Char('w') if app.view == View::Dashboard => {
            if let Some(item) = app.dashboard_continue.get(app.dashboard_continue_idx).cloned() {
                let year = app
                    .backend
                    .database
                    .get_media(item.media_id)
                    .ok()
                    .flatten()
                    .and_then(|(_, _, _, y, _)| y);
                app.message = app.ext_ui.open_media_actions(
                    &app.backend,
                    item.media_id,
                    item.media_type,
                    item.title,
                    year,
                    item.progress,
                );
            }
        }
        KeyCode::Char('/') => {
            app.search_backup = app.query.clone();
            app.input = app.query.clone().unwrap_or_default();
            app.prompt = Some(Prompt::Search);
        }
        KeyCode::Char('E') => {
            app.message = app.ext_ui.open_manager(&app.backend);
        }
        KeyCode::Char('w') | KeyCode::Enter if app.view == View::Catalog => {
            if let Some((id, kind, title, year)) = app.catalog.get(app.selected).cloned() {
                let progress = app
                    .library
                    .iter()
                    .find(|item| item.media_id == id)
                    .map(|item| item.progress)
                    .unwrap_or(0.0);
                app.message = app
                    .ext_ui
                    .open_media_actions(&app.backend, id, kind, title, year, progress);
            }
        }
        KeyCode::Char('y') if app.view == View::Catalog => {
            if let Some((_, _, title)) = app.selected_catalog() {
                app.message = if extensions_ui::copy_to_clipboard(&title) {
                    format!("Copied title: {title}")
                } else {
                    format!("Clipboard tool unavailable (install wl-copy/xclip); title: {title}")
                };
            }
        }
        KeyCode::Char('Y') if app.view == View::Catalog => {
            if let Some((id, kind, title)) = app.selected_catalog() {
                let url = match kind.as_str() {
                    "anime" => app.backend.database.get_anime(id).ok().flatten().and_then(|x| x.3),
                    "manga" => app.backend.database.get_manga(id).ok().flatten().and_then(|x| x.3),
                    _ => None,
                };
                app.message = match url {
                    Some(u) if extensions_ui::copy_to_clipboard(&u) => format!("Copied AniList URL for {title}"),
                    Some(u) => format!("URL: {u}"),
                    None => format!("No AniList URL saved for {title}"),
                };
            }
        }
        KeyCode::Char('B') if app.view == View::Catalog => {
            if let Some((id, kind, title)) = app.selected_catalog() {
                let url = match kind.as_str() {
                    "anime" => app.backend.database.get_anime(id).ok().flatten().and_then(|x| x.3),
                    "manga" => app.backend.database.get_manga(id).ok().flatten().and_then(|x| x.3),
                    _ => None,
                };
                app.message = match url {
                    Some(u) if extensions_ui::open_with_xdg(&u) => format!("Opened {title} on AniList"),
                    Some(u) => format!("Could not launch browser for {u}"),
                    None => format!("No AniList URL saved for {title}"),
                };
            }
        }
        KeyCode::Char('I') => app.prompt(Prompt::AniListSync),
        KeyCode::Char('A') => app.prompt(Prompt::AniListClientId),
        KeyCode::Char('T') => app.prompt(Prompt::AniListToken),
        KeyCode::Char('U') => {
            if app.anilist_push_running {
                app.message = "AniList push is already running…".into();
                return false;
            }
            let token = match app.backend.database.get_setting("anilist_access_token") {
                Ok(Some(token)) => token,
                Ok(None) => {
                    app.message = "Authorize AniList first with A, then save your token with T".into();
                    return false;
                }
                Err(error) => {
                    app.message = format!("Could not read AniList token: {error}");
                    return false;
                }
            };

            let mut entries = match app.backend.database.get_dirty_anilist_sync_entries() {
                Ok(entries) => entries,
                Err(error) => {
                    app.message = format!("Could not read changed AniList entries: {error}");
                    return false;
                }
            };

            if app.view == View::Catalog {
                if let Some((media_id, _, _)) = app.selected_catalog() {
                    if let Ok(Some(selected_entry)) =
                        app.backend.database.get_anilist_sync_entry(media_id)
                    {
                        if !entries.iter().any(|e| e.media_id == selected_entry.media_id) {
                            entries.push(selected_entry);
                        }
                    }
                }
            } else if entries.is_empty() {
                entries = match app.backend.database.get_anilist_sync_entries() {
                    Ok(all) => all,
                    Err(error) => {
                        app.message = format!("Could not read linked AniList entries: {error}");
                        return false;
                    }
                };
            }

            if entries.is_empty() {
                app.message = "No linked anime or manga entries to push. Import your AniList list first or add AniList URLs in metadata.".into();
                return false;
            }

            let total = entries.len();
            let tx = app.anilist_push_tx.clone();
            app.anilist_push_running = true;
            app.message = format!("Pushing {total} {} to AniList…", if total == 1 { "entry" } else { "entries" });
            std::thread::spawn(move || {
                let mut synced = 0;
                let mut first_error = None;
                for (idx, entry) in entries.iter().enumerate() {
                    match backend::anilist::push_entry(&token, entry) {
                        Ok(()) => {
                            synced += 1;
                            let _ = tx.send(AniListPushEvent::EntrySynced {
                                media_id: entry.media_id,
                                done: idx + 1,
                                total,
                            });
                        }
                        Err(error) => {
                            if first_error.is_none() {
                                first_error = Some(error);
                            }
                            if first_error.as_deref().is_some_and(|e| e.contains("401 Unauthorized")) {
                                break;
                            }
                        }
                    }
                }
                let _ = tx.send(AniListPushEvent::Finished {
                    synced,
                    total,
                    first_error,
                });
            });
        }
        KeyCode::Char('a') if app.view != View::Dashboard => app.prompt(Prompt::AddType),
        KeyCode::Char('c') if app.view == View::Catalog => {
            if let Some((id, _, title)) = app.selected_catalog() {
                match app.backend.database.is_in_library(id) {
                    Ok(true) => app.message = format!("{title} is already in your library"),
                    Ok(false) => {
                        app.message = match app.backend.database.add_to_library(id) {
                            Ok(_) => format!("Added {title} to library"),
                            Err(e) => e.to_string(),
                        }
                    }
                    Err(e) => app.message = e.to_string(),
                }
            }
        }
        KeyCode::Char('d') if app.view == View::Catalog => app.with_selected_library(|db, item| {
            let removed = db
                .remove_from_library(item.library_id)
                .map_err(|e| e.to_string())?;
            Ok(if removed {
                format!("Removed {} from library", item.title)
            } else {
                "Item was already removed".into()
            })
        }),
        KeyCode::Char('D') if app.view == View::Catalog => {
            if let Some((id, _, title)) = app.selected_catalog() {
                app.message = match app.backend.database.delete_media(id) {
                    Ok(true) => format!("Deleted {title}"),
                    Ok(false) => "Media not found".into(),
                    Err(e) => e.to_string(),
                };
            }
        }
        KeyCode::Char('e') if app.view == View::Catalog => {
            if let Some((media_id, _, title)) = app.selected_catalog() {
                app.input = title;
                app.prompt = Some(Prompt::Rename { media_id });
            }
        }
        KeyCode::Char('u') if app.view == View::Catalog => {
            if let Some((media_id, _, _)) = app.selected_catalog() {
                app.prompt(Prompt::Cover { media_id });
            }
        }
        KeyCode::Char('m') if app.view == View::Catalog => {
            if let Some((media_id, media_type, _)) = app.selected_catalog() {
                app.input = prefill_metadata(&app.backend.database, media_id, &media_type);
                app.prompt = Some(Prompt::Metadata {
                    media_id,
                    media_type,
                });
            }
        }
        KeyCode::Char('z') if app.view == View::Catalog => {
            if let Some((media_id, media_type, title)) = app.selected_catalog() {
                let result = match media_type.as_str() {
                    "anime" => app.backend.database.delete_anime(media_id),
                    "manga" => app.backend.database.delete_manga(media_id),
                    "novel" => app.backend.database.delete_novel(media_id),
                    "game" => app.backend.database.delete_game(media_id),
                    _ => return false,
                };
                app.message = match result {
                    Ok(true) => format!("Removed {media_type} details for {title}"),
                    Ok(false) => "No media details to remove".into(),
                    Err(error) => error.to_string(),
                };
            }
        }
        KeyCode::Char('X') => app.prompt(Prompt::ClearLibrary),
        KeyCode::Char('+') | KeyCode::Char('=') if app.view == View::Catalog => app
            .with_selected_library(|db, item| {
                db.increment_progress(item.library_id, 1.0)
                    .map_err(|e| e.to_string())?;
                Ok("Progress increased".into())
            }),
        KeyCode::Char('-') if app.view == View::Catalog => app.with_selected_library(|db, item| {
            db.decrement_progress(item.library_id, 1.0)
                .map_err(|e| e.to_string())?;
            Ok("Progress decreased".into())
        }),
        KeyCode::Char('p') if app.view == View::Catalog => {
            app.input = app
                .selected_library()
                .map(|item| item.progress.to_string())
                .unwrap_or_default();
            app.prompt = Some(Prompt::Progress);
        }
        KeyCode::Char('t') if app.view == View::Catalog => {
            app.input = app
                .selected_library()
                .and_then(|item| item.total_progress)
                .map(|t| t.to_string())
                .unwrap_or_default();
            app.prompt = Some(Prompt::Total);
        }
        KeyCode::Char('r') if app.view == View::Catalog => app.with_selected_library(|db, item| {
            db.reset_progress(item.library_id)
                .map_err(|e| e.to_string())?;
            Ok("Progress reset".into())
        }),
        KeyCode::Char('s') if app.view == View::Catalog => app.with_selected_library(|db, item| {
            let next = match item.status.as_str() {
                "planned" => "in_progress",
                "in_progress" => "on_hold",
                "on_hold" => "dropped",
                "dropped" => "planned",
                _ => "planned",
            };
            db.update_status(item.library_id, next)
                .map_err(|e| e.to_string())?;
            Ok(format!("Status: {}", next.replace('_', " ")))
        }),
        KeyCode::Char('C') if app.view == View::Catalog => app.with_selected_library(|db, item| {
            db.mark_completed(item.library_id)
                .map_err(|e| e.to_string())?;
            Ok("Marked completed".into())
        }),
        KeyCode::Char('P') if app.view == View::Catalog => app.with_selected_library(|db, item| {
            db.mark_as_planned(item.library_id)
                .map_err(|e| e.to_string())?;
            Ok("Moved to planned".into())
        }),
        KeyCode::Char('f') if app.view == View::Catalog => app.with_selected_library(|db, item| {
            db.update_favorite(item.library_id, !item.is_favorite)
                .map_err(|e| e.to_string())?;
            Ok(if item.is_favorite {
                "Removed favorite".into()
            } else {
                "Added favorite".into()
            })
        }),
        KeyCode::Char('l') if app.view == View::Catalog => {
            app.catalog_availability = match app.catalog_availability {
                None => Some(true),
                Some(true) => Some(false),
                Some(false) => None,
            };
            app.selected = 0;
        }
        KeyCode::Char('v') if app.view == View::Catalog => {
            app.input = app
                .selected_library()
                .and_then(|item| item.score)
                .map(|s| format!("{s:.1}"))
                .unwrap_or_default();
            app.prompt = Some(Prompt::Score);
        }
        KeyCode::Char('n') if app.view == View::Catalog => {
            app.input = app
                .selected_library()
                .and_then(|item| item.notes)
                .unwrap_or_default();
            app.prompt = Some(Prompt::Notes);
        }
        KeyCode::Char('b') if app.view == View::Catalog => {
            app.input = app
                .selected_library()
                .and_then(|item| app.backend.database.get_dates(item.library_id).ok().flatten())
                .map(|(s, f)| format!("{},{}", s.unwrap_or_default(), f.unwrap_or_default()))
                .unwrap_or_default();
            app.prompt = Some(Prompt::Dates);
        }
        KeyCode::Char('F') if app.view == View::Catalog => {
            app.catalog_favorites_only = !app.catalog_favorites_only;
            app.selected = 0;
        }
        KeyCode::Char('x') if app.view == View::Catalog => {
            app.catalog_type = match app.catalog_type.as_deref() {
                None => Some("anime".into()),
                Some("anime") => Some("manga".into()),
                Some("manga") => Some("novel".into()),
                Some("novel") => Some("movie".into()),
                Some("movie") => Some("game".into()),
                _ => None,
            };
            app.query = None;
            app.selected = 0;
        }
        KeyCode::Char('h') if app.view == View::Catalog => {
            app.catalog_status_filter = match app.catalog_status_filter.as_deref() {
                None => Some("planned".into()),
                Some("planned") => Some("in_progress".into()),
                Some("in_progress") => Some("completed".into()),
                Some("completed") => Some("on_hold".into()),
                Some("on_hold") => Some("dropped".into()),
                _ => None,
            };
            app.query = None;
            app.selected = 0;
        }
        KeyCode::Char('o') if app.view == View::Catalog => {
            app.catalog_sort_by = match app.catalog_sort_by.as_str() {
                "updated" => "title",
                "title" => "score",
                "score" => "progress",
                "progress" => "year",
                _ => "updated",
            }
            .into();
            app.selected = 0;
        }
        KeyCode::Char('O') if app.view == View::Catalog => {
            app.catalog_descending = !app.catalog_descending;
            app.selected = 0;
        }
        KeyCode::Char('0') if app.view == View::Catalog => {
            app.query = None;
            app.catalog_type = None;
            app.catalog_availability = None;
            app.catalog_status_filter = None;
            app.catalog_favorites_only = false;
            app.catalog_sort_by = "updated".into();
            app.catalog_descending = false;
            app.message = "Collection filters cleared".into();
            app.selected = 0;
        }
        KeyCode::Char('g') if app.view == View::Dashboard => {
            app.message = match app.backend.database.get_random_media() {
                Ok(Some(item)) => format!("Try: {}", item.title),
                Ok(None) => "Your collection is empty".into(),
                Err(e) => e.to_string(),
            };
        }
        _ => {}
    }
    false
}

fn draw(frame: &mut ratatui::Frame<'_>, app: &App) {
    let theme = &app.theme;
    let areas = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(3),
            Constraint::Min(5),
            Constraint::Length(3),
        ])
        .split(frame.area());

    let busy = !app.pending_covers.is_empty() || app.anilist_push_running || app.ext_ui.is_busy();
    let spinner = if busy {
        const FRAMES: &[&str] = &["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏"];
        format!(" {} ", FRAMES[app.tick % FRAMES.len()])
    } else {
        String::new()
    };

    let tabs = Tabs::new(vec![
        "1 Dashboard",
        "2 All",
        "3 Anime",
        "4 Manga",
        "5 Novel",
        "6 Movie",
        "7 Game",
    ])
    .select(active_tab(app))
    .style(Style::default().fg(theme.muted))
    .highlight_style(
        Style::default()
            .fg(theme.accent)
            .add_modifier(Modifier::BOLD | Modifier::UNDERLINED),
    )
    .divider(" · ")
    .block(
        Block::default()
            .title(Line::from(vec![
                Span::styled(
                    " NITROTRACK ",
                    Style::default()
                        .fg(theme.accent)
                        .add_modifier(Modifier::BOLD),
                ),
                Span::styled(
                    format!("· {} ", theme.name),
                    Style::default().fg(theme.accent_secondary),
                ),
                Span::styled(spinner, Style::default().fg(theme.warning)),
            ]))
            .borders(Borders::BOTTOM)
            .border_style(Style::default().fg(theme.border)),
    );
    frame.render_widget(tabs, areas[0]);
    match app.view {
        View::Dashboard => draw_dashboard(frame, app, areas[1]),
        View::Catalog => draw_catalog(frame, app, areas[1]),
    }

    let footer = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(1),
            Constraint::Length(1),
            Constraint::Length(1),
        ])
        .split(areas[2]);

    let shortcuts_line = match app.view {
        View::Dashboard => hint_line(
            theme,
            &[
                ("j/k", "select"),
                ("Enter", "open"),
                ("w", "watch/read"),
                ("g", "random"),
                ("E", "extensions"),
                ("I/A/T/U", "AniList"),
                ("\\", "theme"),
                ("?", "help"),
                ("q", "quit"),
            ],
        ),
        View::Catalog => hint_line(
            theme,
            &[
                ("w/Enter", "watch/read"),
                ("/", "search"),
                ("+/-", "progress"),
                ("s/C/v", "status/score"),
                ("x/h/F/o", "filter/sort"),
                ("y/B", "copy/open"),
                ("E", "ext"),
                ("\\", "theme"),
                ("?", "help"),
            ],
        ),
    };
    let secondary_line = match app.view {
        View::Dashboard => Line::from(vec![Span::styled(
            "Tabs: 1–7 or Tab · Tip: press \\ anytime to cycle themes or ? for all keybindings",
            Style::default().fg(theme.muted),
        )]),
        View::Catalog => hint_line(
            theme,
            &[
                ("a", "add"),
                ("c/d/D", "lib/del"),
                ("e/m/u", "edit/meta/cover"),
                ("p/t/r/n/b", "track"),
                ("g/G", "top/end"),
                ("0", "reset filters"),
                ("I/U", "AniList"),
            ],
        ),
    };

    frame.render_widget(Paragraph::new(shortcuts_line), footer[0]);
    frame.render_widget(Paragraph::new(secondary_line), footer[1]);
    frame.render_widget(
        Paragraph::new(Line::from(vec![
            Span::styled("› ", Style::default().fg(theme.accent)),
            Span::styled(app.message.as_str(), message_style(theme, &app.message)),
        ])),
        footer[2],
    );

    if let Some(prompt) = &app.prompt {
        let (label, hint) = match prompt {
            Prompt::Search => ("Search (live)", "type to filter titles live; Esc restores previous search"),
            Prompt::AniListSync => ("Import AniList list", "enter a public AniList username"),
            Prompt::AniListClientId => ("AniList client ID", "enter digits; configure redirect URL as https://anilist.co/api/v2/oauth/pin"),
            Prompt::AniListToken => ("AniList access token", "paste access_token from approved authorization URL"),
            Prompt::AddType => ("Add media", "anime / manga / novel / movie / game"),
            Prompt::AddTitle(_) => ("Title", "enter a title"),
            Prompt::AddYear { .. } => ("Release year", "enter a year or leave empty"),
            Prompt::Rename { .. } => ("Rename media", "enter the new title"),
            Prompt::Cover { .. } => (
                "Cover photo",
                "enter an image file path or URL; empty keeps the current cover",
            ),
            Prompt::Metadata { media_type, .. } => (
                "Media details",
                match media_type.as_str() {
                    "anime" => "episodes,duration,season,AniList URL",
                    "manga" => "chapters,volumes,status,AniList URL",
                    "novel" => "format,chapters,volumes,pages",
                    "game" => "developer,platform,mode",
                    _ => "no details",
                },
            ),
            Prompt::ClearLibrary => (
                "Clear collection?",
                "type CLEAR to remove every collection entry",
            ),
            Prompt::Progress => ("Current progress", "enter a number"),
            Prompt::Total => ("Total progress", "enter a number or leave empty to clear"),
            Prompt::Score => ("Score", "0–10, empty clears the score"),
            Prompt::Notes => ("Notes", "enter notes; empty clears them"),
            Prompt::Dates => ("Dates", "start date,finish date (YYYY-MM-DD)"),
        };
        let area = centered_rect(72, 7, frame.area());
        frame.render_widget(Clear, area);
        frame.render_widget(
            Paragraph::new(vec![
                Line::from(hint).style(Style::default().fg(theme.muted)),
                Line::from(app.input.as_str())
                    .style(Style::default().fg(theme.text).add_modifier(Modifier::BOLD)),
                Line::from("Enter: save    Esc: cancel")
                    .style(Style::default().fg(theme.accent_secondary)),
            ])
            .block(theme.block(format!(" {label} "), true))
            .wrap(Wrap { trim: true }),
            area,
        );
    }
    if app.show_help {
        draw_help_overlay(frame, theme);
    }
    app.ext_ui.draw(frame, theme);
}

fn draw_dashboard(frame: &mut ratatui::Frame<'_>, app: &App, area: Rect) {
    let theme = &app.theme;
    let db = &app.backend.database;
    let stats = db.get_statistics().unwrap_or_default();
    let total = db.get_total_count().unwrap_or(stats.total_count);
    let completed = db.get_completed_count().unwrap_or(stats.completed_count);
    let in_progress = db
        .get_in_progress_count()
        .unwrap_or(stats.in_progress_count);
    let favorites = db.get_favorite_count().unwrap_or(stats.favorite_count);
    let average = db.get_average_score().unwrap_or(stats.average_score);
    let type_counts = ["anime", "manga", "novel", "movie", "game"]
        .map(|kind| (kind, db.get_count_by_type(kind).unwrap_or(0)));
    let status_counts = ["planned", "in_progress", "completed", "on_hold", "dropped"]
        .map(|status| (status, db.get_count_by_status(status).unwrap_or(0)));
    let recent = db.get_recently_updated(8).unwrap_or_default();

    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(4),
            Constraint::Length(3),
            Constraint::Length(4),
            Constraint::Min(4),
        ])
        .split(area);

    // 5 Stat cards
    let cards = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([
            Constraint::Percentage(20),
            Constraint::Percentage(20),
            Constraint::Percentage(20),
            Constraint::Percentage(20),
            Constraint::Percentage(20),
        ])
        .split(chunks[0]);

    let avg_str = average
        .map(|x| format!("{x:.2}"))
        .unwrap_or_else(|| "—".into());
    let card_specs = [
        (" Total ", total.to_string(), theme.accent),
        (" Completed ", completed.to_string(), theme.success),
        (" In Progress ", in_progress.to_string(), theme.info),
        (" Favorites ★ ", favorites.to_string(), theme.favorite),
        (" Avg Score ", avg_str, theme.accent_secondary),
    ];
    for (idx, (title, value, color)) in card_specs.into_iter().enumerate() {
        frame.render_widget(
            Paragraph::new(Line::from(Span::styled(
                format!(" {value}"),
                Style::default().fg(color).add_modifier(Modifier::BOLD),
            )))
            .block(theme.block(title, false)),
            cards[idx],
        );
    }

    // Completion ratio gauge
    let ratio = if total > 0 {
        (completed as f64 / total as f64).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let gauge = Gauge::default()
        .block(theme.block(" Completion Progress ", false))
        .gauge_style(
            Style::default()
                .fg(theme.success)
                .bg(theme.border)
                .add_modifier(Modifier::BOLD),
        )
        .ratio(ratio)
        .label(format!("{completed}/{total} completed ({:.0}%)", ratio * 100.0));
    frame.render_widget(gauge, chunks[1]);

    // Colored type & status breakdown
    let mut type_spans = vec![Span::styled("Types: ", Style::default().fg(theme.muted))];
    for (idx, (kind, count)) in type_counts.iter().enumerate() {
        if idx > 0 {
            type_spans.push(Span::styled("  ·  ", Style::default().fg(theme.border)));
        }
        type_spans.push(Span::styled(
            format!("{kind}: "),
            theme.media_type_style(kind),
        ));
        type_spans.push(Span::styled(
            count.to_string(),
            Style::default().fg(theme.text).add_modifier(Modifier::BOLD),
        ));
    }
    let mut status_spans = vec![Span::styled("Status: ", Style::default().fg(theme.muted))];
    for (idx, (status, count)) in status_counts.iter().enumerate() {
        if idx > 0 {
            status_spans.push(Span::styled("  ·  ", Style::default().fg(theme.border)));
        }
        status_spans.push(Span::styled(
            format!("{}: ", status.replace('_', " ")),
            theme.status_style(status),
        ));
        status_spans.push(Span::styled(
            count.to_string(),
            Style::default().fg(theme.text).add_modifier(Modifier::BOLD),
        ));
    }
    frame.render_widget(
        Paragraph::new(vec![Line::from(type_spans), Line::from(status_spans)])
            .block(theme.block(" Breakdown ", false)),
        chunks[2],
    );

    // Bottom columns: Recently updated & interactive Continue list
    let columns = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Percentage(50), Constraint::Percentage(50)])
        .split(chunks[3]);

    let recent_items: Vec<ListItem> = if recent.is_empty() {
        vec![ListItem::new(Span::styled(
            "No recent activity yet",
            Style::default().fg(theme.muted),
        ))]
    } else {
        recent
            .iter()
            .map(|item| {
                ListItem::new(Line::from(vec![
                    Span::styled(
                        format!("[{}] ", item.media_type),
                        theme.media_type_style(&item.media_type),
                    ),
                    Span::styled(item.title.clone(), Style::default().fg(theme.text)),
                    Span::styled("  ·  ", Style::default().fg(theme.muted)),
                    Span::styled(
                        item.status.replace('_', " "),
                        theme.status_style(&item.status),
                    ),
                ]))
            })
            .collect()
    };
    frame.render_widget(
        List::new(recent_items).block(theme.block(" Recently Updated ", false)),
        columns[0],
    );

    let continue_items: Vec<ListItem> = if app.dashboard_continue.is_empty() {
        vec![ListItem::new(Span::styled(
            "No in-progress items — press 2 to browse",
            Style::default().fg(theme.muted),
        ))]
    } else {
        app.dashboard_continue
            .iter()
            .map(|item| {
                let prog = item
                    .percentage
                    .map(|x| format!("{} ({x}%)", item.progress))
                    .unwrap_or_else(|| format!("{}", item.progress));
                ListItem::new(Line::from(vec![
                    Span::styled(
                        format!("[{}] ", item.media_type),
                        theme.media_type_style(&item.media_type),
                    ),
                    Span::styled(item.title.clone(), Style::default().fg(theme.text)),
                    Span::styled(format!("  ·  {prog}"), Style::default().fg(theme.accent)),
                ]))
            })
            .collect()
    };
    let mut continue_state = ListState::default();
    if !app.dashboard_continue.is_empty() {
        continue_state.select(Some(
            app.dashboard_continue_idx
                .min(app.dashboard_continue.len().saturating_sub(1)),
        ));
    }
    frame.render_stateful_widget(
        List::new(continue_items)
            .block(theme.block(" Continue (j/k · Enter jump · w watch/read) ", true))
            .highlight_style(theme.highlight_style()),
        columns[1],
        &mut continue_state,
    );
}

fn draw_catalog(frame: &mut ratatui::Frame<'_>, app: &App, area: Rect) {
    let theme = &app.theme;
    let library_by_id: HashMap<_, _> = app
        .library
        .iter()
        .map(|item| (item.media_id, item))
        .collect();
    let rows = app
        .catalog
        .iter()
        .enumerate()
        .map(|(index, (id, kind, title, _year))| {
            let library_item = library_by_id.get(id).copied();
            let status_raw = library_item
                .map(|item| item.status.as_str())
                .unwrap_or("available");
            let status = if status_raw == "available" {
                "Available".to_owned()
            } else {
                status_raw.replace('_', " ")
            };
            let progress = library_item
                .map(|item| {
                    let total_suffix = item
                        .total_progress
                        .map(|t| format!("/{t}"))
                        .unwrap_or_default();
                    format!(
                        "{}{}{}",
                        item.progress,
                        total_suffix,
                        item.progress_unit
                            .as_deref()
                            .filter(|u| !u.is_empty())
                            .map(|unit| format!(" {unit}"))
                            .unwrap_or_default()
                    )
                })
                .unwrap_or_default();
            let score = library_item
                .and_then(|item| item.score)
                .map(|score| format!("{score:.1}"))
                .unwrap_or_default();
            let favorite = if library_item.is_some_and(|item| item.is_favorite) {
                "★"
            } else {
                ""
            };
            let is_selected = index == app.selected;
            if is_selected {
                Row::new(vec![
                    Cell::from(title.clone()),
                    Cell::from(kind.clone()),
                    Cell::from(status),
                    Cell::from(progress),
                    Cell::from(score),
                    Cell::from(favorite),
                ])
                .style(theme.highlight_style())
            } else {
                Row::new(vec![
                    Cell::from(title.clone()).style(Style::default().fg(theme.text)),
                    Cell::from(kind.clone()).style(theme.media_type_style(kind)),
                    Cell::from(status).style(theme.status_style(status_raw)),
                    Cell::from(progress).style(Style::default().fg(theme.muted)),
                    Cell::from(score).style(Style::default().fg(theme.accent_secondary)),
                    Cell::from(favorite).style(Style::default().fg(theme.favorite)),
                ])
            }
        });
    let pos_label = if app.catalog.is_empty() {
        "0/0".to_owned()
    } else {
        format!("{}/{}", app.selected + 1, app.catalog.len())
    };
    let search_badge = app
        .query
        .as_deref()
        .map(|q| format!(" · \"{q}\""))
        .unwrap_or_default();
    let table = Table::new(
        rows,
        [
            Constraint::Percentage(38),
            Constraint::Length(8),
            Constraint::Percentage(18),
            Constraint::Percentage(20),
            Constraint::Length(6),
            Constraint::Length(3),
        ],
    )
    .header(
        Row::new(["Title", "Type", "Status", "Progress", "Score", "★"]).style(
            Style::default()
                .fg(theme.accent)
                .add_modifier(Modifier::BOLD),
        ),
    )
    .block(theme.block(
        format!(
            " All · {} · {} · {} · {} {} · [{}]{} ",
            app.catalog_type.as_deref().unwrap_or("all types"),
            match app.catalog_availability {
                Some(true) => "in library",
                Some(false) => "available",
                None => "all media",
            },
            app.catalog_status_filter
                .as_deref()
                .unwrap_or("all statuses"),
            if app.catalog_favorites_only {
                "favorites"
            } else {
                match app.catalog_sort_by.as_str() {
                    "updated" => "recent",
                    "year" => "year",
                    field => field,
                }
            },
            if app.catalog_descending { "↓" } else { "↑" },
            pos_label,
            search_badge
        ),
        true,
    ));
    let columns = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Percentage(70), Constraint::Percentage(30)])
        .split(area);
    let mut table_state = TableState::default();
    table_state.select(Some(app.selected));
    frame.render_stateful_widget(table, columns[0], &mut table_state);
    let details_lines = app
        .selected_catalog()
        .map(|(id, kind, title)| {
            let media = app.backend.database.get_media(id).ok().flatten();
            let (year, description) = media
                .map(|(_, _, description, year, _)| {
                    (
                        year.map(|year| year.to_string())
                            .unwrap_or_else(|| "—".into()),
                        description.unwrap_or_else(|| "—".into()),
                    )
                })
                .unwrap_or_else(|| ("—".into(), "—".into()));
            let info = format_media_details(&app.backend.database, id, &kind);
            let mut lines = vec![
                Line::from(Span::styled(
                    title,
                    Style::default()
                        .fg(theme.accent)
                        .add_modifier(Modifier::BOLD),
                )),
                Line::from(vec![
                    Span::styled(kind.clone(), theme.media_type_style(&kind)),
                    Span::styled(format!(" · Year: {year}"), Style::default().fg(theme.muted)),
                ]),
                Line::from(""),
            ];
            if description != "—" {
                lines.push(Line::from(description).style(Style::default().fg(theme.text)));
                lines.push(Line::from(""));
            }
            for line in info.lines() {
                lines.push(Line::from(line.to_owned()).style(Style::default().fg(theme.muted)));
            }
            if let Some(item) = app.library.iter().find(|item| item.media_id == id) {
                lines.push(Line::from(""));
                lines.push(Line::from(Span::styled(
                    "Library",
                    Style::default()
                        .fg(theme.accent_secondary)
                        .add_modifier(Modifier::BOLD),
                )));
                lines.push(Line::from(vec![
                    Span::styled("Status: ", Style::default().fg(theme.muted)),
                    Span::styled(
                        item.status.replace('_', " "),
                        theme.status_style(&item.status),
                    ),
                ]));
                lines.push(Line::from(format!(
                    "Progress: {} / {} {}",
                    item.progress,
                    item.total_progress
                        .map(|v| v.to_string())
                        .unwrap_or_else(|| "?".into()),
                    item.progress_unit.as_deref().unwrap_or("")
                )));
                lines.push(Line::from(format!(
                    "Score: {}  ·  Favorite: {}",
                    item.score
                        .map(|v| format!("{v:.1}"))
                        .unwrap_or_else(|| "—".into()),
                    if item.is_favorite { "★ yes" } else { "no" }
                )));
                if let Some(notes) = item.notes.as_deref().filter(|n| !n.is_empty()) {
                    lines.push(
                        Line::from(format!("Notes: {notes}"))
                            .style(Style::default().fg(theme.text)),
                    );
                }
            } else {
                lines.push(Line::from(""));
                lines.push(
                    Line::from("Not in your library (press c to add)")
                        .style(Style::default().fg(theme.muted)),
                );
            }
            lines
        })
        .unwrap_or_else(|| {
            vec![Line::from("Select media to see its details").style(Style::default().fg(theme.muted))]
        });
    let side = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Percentage(48), Constraint::Percentage(52)])
        .split(columns[1]);
    frame.render_widget(
        Paragraph::new(details_lines)
            .wrap(Wrap { trim: true })
            .block(theme.block(" Media Details ", false)),
        side[0],
    );
    let has_cover = app
        .selected_catalog()
        .and_then(|(id, _, _)| app.backend.database.get_media(id).ok().flatten())
        .and_then(|(_, _, _, _, cover)| cover)
        .is_some();
    frame.render_widget(
        Paragraph::new(if has_cover {
            Line::from("")
        } else {
            Line::from(Span::styled("No cover set (press u to set)", Style::default().fg(theme.muted)))
        })
        .block(theme.block(" Cover ", false)),
        side[1],
    );
}

fn draw_help_overlay(frame: &mut ratatui::Frame<'_>, theme: &theme::Theme) {
    let area = centered_rect(82, 24, frame.area());
    frame.render_widget(Clear, area);
    let rows = vec![
        ("Navigation", "1–7 / Tab switch tabs · j/k move · g/G top/end · PgUp/PgDn/Ctrl-u/d jump 10"),
        ("Search & Filter", "/ live search · x type · h status · F favorites · l library · o/O sort · 0 reset"),
        ("Library & Edit", "a add · c/d lib · D delete · e rename · m metadata · u cover · y/Y copy · B browser"),
        ("Progress", "+/- step · p progress · t total · r reset · s status · C complete · P plan · v score · n notes · b dates"),
        ("AniList Sync", "I import user list · A client ID · T access token · U push changes in background"),
        ("Extensions", "E Extension Manager · w / Enter open Watch/Read/Torrent for selected anime/manga"),
        ("Manga Reader", "j/k scroll · Space/Bksp page · +/- width · m Scroll/Page mode · [/] chapter · d/D del cache"),
        ("Themes & UI", "\\ cycle theme (auto-rotates every launch) · ? toggle help · q / Esc quit"),
    ];
    let lines: Vec<Line> = rows
        .into_iter()
        .flat_map(|(cat, desc)| {
            vec![
                Line::from(vec![
                    Span::styled(
                        format!("{cat:<16} "),
                        Style::default()
                            .fg(theme.accent)
                            .add_modifier(Modifier::BOLD),
                    ),
                    Span::styled(desc, Style::default().fg(theme.text)),
                ]),
                Line::from(""),
            ]
        })
        .collect();
    frame.render_widget(
        Paragraph::new(lines)
            .wrap(Wrap { trim: true })
            .block(theme.block(" Keybindings & Help (? / Esc to close) ", true)),
        area,
    );
}

fn hint_line<'a>(theme: &theme::Theme, pairs: &[(&'a str, &'a str)]) -> Line<'a> {
    let mut spans = Vec::with_capacity(pairs.len() * 3);
    for (idx, (key, label)) in pairs.iter().enumerate() {
        if idx > 0 {
            spans.push(Span::styled(" · ", Style::default().fg(theme.border)));
        }
        spans.push(Span::styled(
            *key,
            Style::default()
                .fg(theme.accent)
                .add_modifier(Modifier::BOLD),
        ));
        spans.push(Span::styled(
            format!(" {label}"),
            Style::default().fg(theme.muted),
        ));
    }
    Line::from(spans)
}

fn message_style(theme: &theme::Theme, msg: &str) -> Style {
    let lower = msg.to_ascii_lowercase();
    if lower.contains("error")
        || lower.contains("failed")
        || lower.contains("could not")
        || lower.contains("invalid")
        || lower.contains("must be")
        || lower.contains("unauthorized")
    {
        Style::default().fg(theme.danger)
    } else if lower.contains('…') || lower.contains("pushing") || lower.contains("fetching") {
        Style::default().fg(theme.warning)
    } else if lower.starts_with("pushed")
        || lower.starts_with("updated")
        || lower.starts_with("added")
        || lower.starts_with("installed")
        || lower.starts_with("theme:")
        || lower.starts_with("copied")
        || lower.starts_with("opened")
        || lower.starts_with("imported")
    {
        Style::default().fg(theme.success)
    } else {
        Style::default().fg(theme.info)
    }
}

fn prefill_metadata(db: &backend::database::Database, media_id: i64, kind: &str) -> String {
    match kind {
        "anime" => db
            .get_anime(media_id)
            .ok()
            .flatten()
            .map(|(ep, dur, season, url)| {
                format!(
                    "{},{},{},{}",
                    ep.map(|n| n.to_string()).unwrap_or_default(),
                    dur.map(|n| n.to_string()).unwrap_or_default(),
                    season.unwrap_or_default(),
                    url.unwrap_or_default()
                )
            })
            .unwrap_or_default(),
        "manga" => db
            .get_manga(media_id)
            .ok()
            .flatten()
            .map(|(ch, vol, status, url)| {
                format!(
                    "{},{},{},{}",
                    ch.map(|n| n.to_string()).unwrap_or_default(),
                    vol.map(|n| n.to_string()).unwrap_or_default(),
                    status.unwrap_or_default(),
                    url.unwrap_or_default()
                )
            })
            .unwrap_or_default(),
        "novel" => db
            .get_novel(media_id)
            .ok()
            .flatten()
            .map(|(fmt, ch, vol, pg)| {
                format!(
                    "{},{},{},{}",
                    fmt.unwrap_or_default(),
                    ch.map(|n| n.to_string()).unwrap_or_default(),
                    vol.map(|n| n.to_string()).unwrap_or_default(),
                    pg.map(|n| n.to_string()).unwrap_or_default()
                )
            })
            .unwrap_or_default(),
        "game" => db
            .get_game(media_id)
            .ok()
            .flatten()
            .map(|(dev, plat, mode)| {
                format!(
                    "{},{},{}",
                    dev.unwrap_or_default(),
                    plat.unwrap_or_default(),
                    mode.unwrap_or_default()
                )
            })
            .unwrap_or_default(),
        _ => String::new(),
    }
}

fn format_media_details(db: &backend::database::Database, media_id: i64, kind: &str) -> String {
    match kind {
        "anime" => match db.get_anime(media_id).ok().flatten() {
            Some((episodes, duration, season, anilist_url)) => format!(
                "Anime details\nEpisodes: {}\nEpisode length: {} min\nSeason: {}\nAniList: {}",
                episodes
                    .map(|n| n.to_string())
                    .unwrap_or_else(|| "—".into()),
                duration
                    .map(|n| n.to_string())
                    .unwrap_or_else(|| "—".into()),
                season.unwrap_or_else(|| "—".into()),
                anilist_url.unwrap_or_else(|| "—".into())
            ),
            None => "Anime details\nNo details saved".into(),
        },
        "manga" => match db.get_manga(media_id).ok().flatten() {
            Some((chapters, volumes, status, anilist_url)) => format!(
                "Manga details\nChapters: {}\nVolumes: {}\nPublication: {}\nAniList: {}",
                chapters
                    .map(|n| n.to_string())
                    .unwrap_or_else(|| "—".into()),
                volumes.map(|n| n.to_string()).unwrap_or_else(|| "—".into()),
                status.unwrap_or_else(|| "—".into()),
                anilist_url.unwrap_or_else(|| "—".into())
            ),
            None => "Manga details\nNo details saved".into(),
        },
        "novel" => match db.get_novel(media_id).ok().flatten() {
            Some((format, chapters, volumes, pages)) => format!(
                "Novel details\nFormat: {}\nChapters: {}\nVolumes: {}\nPages: {}",
                format.unwrap_or_else(|| "—".into()),
                chapters
                    .map(|n| n.to_string())
                    .unwrap_or_else(|| "—".into()),
                volumes.map(|n| n.to_string()).unwrap_or_else(|| "—".into()),
                pages.map(|n| n.to_string()).unwrap_or_else(|| "—".into())
            ),
            None => "Novel details\nNo details saved".into(),
        },
        "game" => match db.get_game(media_id).ok().flatten() {
            Some((developer, platform, mode)) => format!(
                "Game details\nDeveloper: {}\nPlatform: {}\nMode: {}",
                developer.unwrap_or_else(|| "—".into()),
                platform.unwrap_or_else(|| "—".into()),
                mode.unwrap_or_else(|| "—".into())
            ),
            None => "Game details\nNo details saved".into(),
        },
        _ => "No type-specific details".into(),
    }
}

fn centered_rect(width: u16, height: u16, area: Rect) -> Rect {
    let vertical = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Min(0),
            Constraint::Length(height),
            Constraint::Min(0),
        ])
        .split(area);
    Layout::default()
        .direction(Direction::Horizontal)
        .constraints([
            Constraint::Min(0),
            Constraint::Length(width.min(area.width)),
            Constraint::Min(0),
        ])
        .split(vertical[1])[1]
}

fn render_selected_cover(
    app: &mut App,
    terminal: &mut Terminal<CrosstermBackend<io::Stdout>>,
) -> io::Result<()> {
    let selected_cover = if app.view == View::Catalog
        && app.prompt.is_none()
        && !app.show_help
        && !app.ext_ui.is_open()
    {
        app.selected_catalog().and_then(|(id, _, _)| {
            app.backend
                .database
                .get_media(id)
                .ok()
                .flatten()
                .and_then(|(_, _, _, _, cover)| cover.map(|cover| (id, cover)))
        })
    } else {
        None
    };
    let size = terminal.size()?;
    let image_area = cover_image_area(Rect {
        x: 0,
        y: 0,
        width: size.width,
        height: size.height,
    });
    let identity = selected_cover
        .as_ref()
        .map(|(id, cover)| (*id, cover.clone(), image_area));
    let rendered_identity = app
        .rendered_cover
        .as_ref()
        .map(|(id, source, _, area)| (*id, source.clone(), *area));
    if identity == rendered_identity {
        return Ok(());
    }

    if app.rendered_cover.take().is_some() {
        clear_kitty_cover();
    }
    let Some((id, cover, area)) = identity else {
        return Ok(());
    };
    if area.width <= 2 || area.height <= 2 {
        return Ok(());
    }
    if app.failed_covers.contains_key(&cover) {
        return Ok(());
    }

    let image_path = if cover.starts_with("https://") || cover.starts_with("http://") {
        let cached = match app.backend.image_cache.path_for(&cover) {
            Ok(path) => path,
            Err(error) => {
                app.message = format!("Could not access cover cache: {error}");
                return Ok(());
            }
        };
        if !cached.is_file() {
            if app.failed_covers.contains_key(&cover) {
                return Ok(());
            }
            if app.pending_covers.insert(cover.clone()) {
                let sender = app.cover_fetch_tx.clone();
                let url = cover.clone();
                std::thread::spawn(move || {
                    let result = backend::image_cache::ImageCache.get_or_fetch(&url);
                    let _ = sender.send(CoverFetchResult {
                        media_id: id,
                        url,
                        result,
                    });
                });
                app.message = "Fetching cover in background…".into();
            }
            return Ok(());
        }
        cached
    } else {
        PathBuf::from(&cover)
    };

    match render_kitty_image(&image_path, area, false) {
        Ok(()) => {
            app.rendered_cover = Some((id, cover, image_path, area));
        }
        Err(message) => {
            app.failed_covers.insert(cover, message.clone());
            app.message = message;
        }
    }
    Ok(())
}

fn render_active_manga_page(
    app: &mut App,
    terminal: &mut Terminal<CrosstermBackend<io::Stdout>>,
) -> io::Result<()> {
    let size = terminal.size()?;
    let dims = window_size()?;
    let frame_area = Rect {
        x: 0,
        y: 0,
        width: size.width,
        height: size.height,
    };
    let Some(target) = app.ext_ui.active_manga_target(
        frame_area,
        dims.columns,
        dims.rows,
        dims.width,
        dims.height,
    ) else {
        if let Some((_, _, is_strip)) = app.rendered_manga_state.take() {
            if is_strip {
                manga_reader::kitty_delete_strip_image();
            } else {
                clear_kitty_cover();
            }
        }
        return Ok(());
    };

    if app.rendered_cover.take().is_some() {
        clear_kitty_cover();
    }

    match target {
        extensions_ui::MangaRenderTarget::File { path, area, key } => {
            let state = (area, key, false);
            if app.rendered_manga_state == Some(state) {
                return Ok(());
            }
            if let Some((_, _, prev_strip)) = app.rendered_manga_state.take() {
                if prev_strip {
                    manga_reader::kitty_delete_strip_image();
                } else {
                    clear_kitty_cover();
                }
            }
            match render_kitty_image(&path, area, false) {
                Ok(()) => app.rendered_manga_state = Some(state),
                Err(message) => app.message = message,
            }
        }
        extensions_ui::MangaRenderTarget::Strip { area, slice_h, key } => {
            let state = (area, key, true);
            if app.rendered_manga_state == Some(state) {
                return Ok(());
            }
            let prev_area_changed = app
                .rendered_manga_state
                .is_some_and(|(prev_area, _, prev_strip)| !prev_strip || prev_area != area);
            if prev_area_changed {
                clear_kitty_cover();
                manga_reader::kitty_delete_strip_image();
            }
            match app.ext_ui.render_active_strip_rgb(slice_h) {
                Ok(Some((w, h, rgb))) => {
                    manga_reader::kitty_draw_rgb_atomic(w, h, rgb, area, slice_h)?;
                    app.rendered_manga_state = Some(state);
                }
                Ok(None) => {}
                Err(message) => app.message = message,
            }
        }
    }
    Ok(())
}

fn render_kitty_image(
    image_path: &std::path::Path,
    area: Rect,
    scale_up: bool,
) -> Result<(), String> {
    let dimensions = window_size().map_err(|e| format!("Kitty preview unavailable: {e}"))?;
    let place = format!(
        "{}x{}@{}x{}",
        area.width.saturating_sub(2),
        area.height.saturating_sub(2),
        area.x + 1,
        area.y + 1
    );
    let window = format!(
        "{},{},{},{}",
        dimensions.columns, dimensions.rows, dimensions.width, dimensions.height
    );
    let mut cmd = std::process::Command::new("kitten");
    cmd.args([
        "icat",
        "--stdin=no",
        "--transfer-mode=stream",
        "--use-window-size",
        &window,
        "--place",
        &place,
    ]);
    if scale_up {
        cmd.arg("--scale-up");
    }
    let status = cmd.arg(image_path).status();
    match status {
        Ok(status) if status.success() => Ok(()),
        Ok(_) => Err("Kitty could not render this image".to_owned()),
        Err(error) => Err(format!("Kitty preview unavailable: {error}")),
    }
}

fn poll_anilist_pushes(app: &mut App) {
    loop {
        match app.anilist_push_rx.try_recv() {
            Ok(AniListPushEvent::EntrySynced {
                media_id,
                done,
                total,
            }) => {
                let _ = app.backend.database.mark_anilist_synced(media_id);
                app.message = format!("Pushing to AniList: {done}/{total}…");
            }
            Ok(AniListPushEvent::Finished {
                synced,
                total,
                first_error,
            }) => {
                app.anilist_push_running = false;
                app.message = match first_error {
                    Some(error) => format!("Pushed {synced}/{total} entries; error: {error}"),
                    None => format!(
                        "Pushed {synced} {} to AniList",
                        if synced == 1 { "entry" } else { "entries" }
                    ),
                };
            }
            Err(TryRecvError::Empty | TryRecvError::Disconnected) => break,
        }
    }
}

fn poll_cover_fetches(app: &mut App) {
    loop {
        match app.cover_fetch_rx.try_recv() {
            Ok(fetched) => {
                app.pending_covers.remove(&fetched.url);
                let still_selected = app
                    .selected_catalog()
                    .is_some_and(|(id, _, _)| id == fetched.media_id)
                    && app
                        .backend
                        .database
                        .get_media(fetched.media_id)
                        .ok()
                        .flatten()
                        .is_some_and(|(_, _, _, _, cover)| {
                            cover.as_deref() == Some(fetched.url.as_str())
                        });
                match fetched.result {
                    Ok(_) => {
                        app.failed_covers.remove(&fetched.url);
                        if still_selected {
                            app.message = "Cover cached".into();
                        }
                    }
                    Err(error) => {
                        let message = error.to_string();
                        app.failed_covers
                            .insert(fetched.url.clone(), message.clone());
                        if still_selected {
                            app.message = format!("Could not fetch cover: {message}");
                        }
                    }
                }
            }
            Err(TryRecvError::Empty | TryRecvError::Disconnected) => break,
        }
    }
}

fn clear_kitty_cover() {
    let _ = std::process::Command::new("kitten")
        .args(["icat", "--clear", "--stdin=no"])
        .status();
}

fn cover_image_area(size: Rect) -> Rect {
    let body = Rect {
        x: 0,
        y: 3,
        width: size.width,
        height: size.height.saturating_sub(7),
    };
    let columns = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Percentage(70), Constraint::Percentage(30)])
        .split(body);
    let side = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Percentage(48), Constraint::Percentage(52)])
        .split(columns[1]);
    side[1]
}

fn nonempty(value: &str) -> Option<&str> {
    let value = value.trim();
    (!value.is_empty()).then_some(value)
}
