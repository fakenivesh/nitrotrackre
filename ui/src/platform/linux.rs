use std::{io, time::Duration};

use backend::{Backend, database::LibraryItem};
use crossterm::{
    event::{self, Event, KeyCode, KeyEvent},
    execute,
    terminal::{EnterAlternateScreen, LeaveAlternateScreen, disable_raw_mode, enable_raw_mode},
};
use ratatui::{
    Terminal,
    backend::CrosstermBackend,
    layout::{Constraint, Direction, Layout, Rect},
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Borders, Cell, Clear, Paragraph, Row, Table, Wrap},
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum View {
    Dashboard,
    Library,
    Catalog,
}

#[derive(Clone)]
enum Prompt {
    Search,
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
    prompt: Option<Prompt>,
    input: String,
    query: Option<String>,
    type_filter: Option<String>,
    status_filter: Option<String>,
    favorites_only: bool,
    sort_by: String,
    descending: bool,
    message: String,
    catalog: Vec<(i64, String, String)>,
    library: Vec<LibraryItem>,
}

pub fn run() -> io::Result<()> {
    enable_raw_mode()?;
    let mut stdout = io::stdout();
    execute!(stdout, EnterAlternateScreen)?;
    let mut terminal = Terminal::new(CrosstermBackend::new(stdout))?;
    let result = app_loop(&mut terminal);
    disable_raw_mode()?;
    execute!(terminal.backend_mut(), LeaveAlternateScreen)?;
    terminal.show_cursor()?;
    result
}

fn app_loop(terminal: &mut Terminal<CrosstermBackend<io::Stdout>>) -> io::Result<()> {
    let mut app = App {
        backend: backend::init(),
        view: View::Dashboard,
        selected: 0,
        prompt: None,
        input: String::new(),
        query: None,
        type_filter: None,
        status_filter: None,
        favorites_only: false,
        sort_by: "updated".into(),
        descending: true,
        message: "Ready".into(),
        catalog: Vec::new(),
        library: Vec::new(),
    };
    loop {
        app.refresh();
        terminal.draw(|frame| draw(frame, &app))?;
        if event::poll(Duration::from_millis(200))? {
            if let Event::Key(key) = event::read()? {
                if handle_key(&mut app, key) {
                    return Ok(());
                }
            }
        }
    }
}

impl App {
    fn refresh(&mut self) {
        if self.view == View::Catalog {
            self.catalog = if let Some(query) = self.query.as_deref() {
                self.backend
                    .database
                    .search_media(query)
                    .unwrap_or_default()
            } else if let Some(kind) = self.type_filter.as_deref() {
                self.backend
                    .database
                    .get_media_by_type(kind)
                    .unwrap_or_default()
                    .into_iter()
                    .map(|(id, title)| (id, kind.to_owned(), title))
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
                            .map(move |(id, title)| (id, kind.to_owned(), title))
                    })
                    .collect()
            };
        } else {
            self.library = if let Some(query) = self.query.as_deref() {
                self.backend
                    .database
                    .search_library(query)
                    .unwrap_or_default()
            } else if self.favorites_only {
                self.backend.database.get_favorites().unwrap_or_default()
            } else if self.type_filter.is_none() && self.status_filter.is_none() {
                self.backend.database.get_library().unwrap_or_default()
            } else {
                self.backend
                    .database
                    .filter_library(
                        self.type_filter.as_deref(),
                        self.status_filter.as_deref(),
                        false,
                    )
                    .unwrap_or_default()
            };
            if self.query.is_none()
                && self.type_filter.is_none()
                && self.status_filter.is_none()
                && !self.favorites_only
            {
                self.library = if self.sort_by == "updated" {
                    self.backend.database.get_library().unwrap_or_default()
                } else {
                    self.backend
                        .database
                        .sort_library(&self.sort_by, self.descending)
                        .unwrap_or_default()
                };
            } else {
                match self.sort_by.as_str() {
                    "title" => self.library.sort_by_key(|item| item.title.to_lowercase()),
                    "score" => self.library.sort_by(|a, b| {
                        a.score
                            .partial_cmp(&b.score)
                            .unwrap_or(std::cmp::Ordering::Equal)
                    }),
                    "progress" => self.library.sort_by(|a, b| {
                        a.progress
                            .partial_cmp(&b.progress)
                            .unwrap_or(std::cmp::Ordering::Equal)
                    }),
                    _ => {}
                }
                if self.descending {
                    self.library.reverse();
                }
            }
        }
        let len = self.current_len();
        self.selected = self.selected.min(len.saturating_sub(1));
    }

    fn current_len(&self) -> usize {
        match self.view {
            View::Catalog => self.catalog.len(),
            View::Library => self.library.len(),
            View::Dashboard => 0,
        }
    }

    fn selected_library(&self) -> Option<LibraryItem> {
        self.library.get(self.selected).cloned()
    }
    fn selected_catalog(&self) -> Option<(i64, String, String)> {
        self.catalog.get(self.selected).cloned()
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
                        let cover = if input.is_empty() { cover } else { Some(input.clone()) };
                        match self.backend.database.update_media(
                            media_id, &kind, &title, description.as_deref(), year, cover.as_deref(),
                        ) {
                            Ok(true) => if input.is_empty() { "Cover unchanged".into() } else { "Cover photo saved".into() },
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
                    self.message = "Library clear cancelled; enter CLEAR to confirm".into();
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
        let fields: Vec<_> = input.splitn(4, ',').map(str::trim).collect();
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
                db.update_anime(media_id, episodes, duration, season)
                    .and_then(|updated| {
                        if updated {
                            Ok(())
                        } else {
                            db.add_anime(media_id, episodes, duration, season)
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
                db.update_manga(media_id, chapters, volumes, status)
                    .and_then(|updated| {
                        if updated {
                            Ok(())
                        } else {
                            db.add_manga(media_id, chapters, volumes, status)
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
            "anime" => self.backend.database.add_anime(id, None, None, None),
            "manga" => self.backend.database.add_manga(id, None, None, None),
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
            self.message = "Select a library item first".into();
            return;
        };
        self.message = match action(&self.backend.database, &item) {
            Ok(message) => message,
            Err(error) => error,
        };
    }
}

fn handle_key(app: &mut App, key: KeyEvent) -> bool {
    if app.prompt.is_some() {
        match key.code {
            KeyCode::Esc => {
                app.prompt = None;
                app.message = "Cancelled".into();
            }
            KeyCode::Enter => app.submit_prompt(),
            KeyCode::Backspace => {
                app.input.pop();
            }
            KeyCode::Char(ch) => app.input.push(ch),
            _ => {}
        }
        return false;
    }
    match key.code {
        KeyCode::Char('q') | KeyCode::Esc => return true,
        KeyCode::Char('1') => app.view = View::Dashboard,
        KeyCode::Char('2') => app.view = View::Library,
        KeyCode::Char('3') => app.view = View::Catalog,
        KeyCode::Tab => {
            app.view = match app.view {
                View::Dashboard => View::Library,
                View::Library => View::Catalog,
                View::Catalog => View::Dashboard,
            }
        }
        KeyCode::Down | KeyCode::Char('j') => {
            app.selected = (app.selected + 1).min(app.current_len().saturating_sub(1))
        }
        KeyCode::Up | KeyCode::Char('k') => app.selected = app.selected.saturating_sub(1),
        KeyCode::Char('/') => app.prompt(Prompt::Search),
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
        KeyCode::Char('d') if app.view == View::Library => app.with_selected_library(|db, item| {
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
        KeyCode::Char('i') if app.view == View::Catalog => {
            if let Some((media_id, _, title)) = app.selected_catalog() {
                app.message = match app.backend.database.get_media(media_id) {
                    Ok(Some((_, _, _, _, Some(path)))) => {
                        match std::process::Command::new("xdg-open").arg(&path).spawn() {
                            Ok(_) => format!("Opening cover for {title}"),
                            Err(error) => format!("Could not open cover: {error}"),
                        }
                    }
                    Ok(_) => "No cover photo set; press u to add a file path or URL".into(),
                    Err(error) => error.to_string(),
                };
            }
        }
        KeyCode::Char('m') if app.view == View::Catalog => {
            if let Some((media_id, media_type, _)) = app.selected_catalog() {
                app.prompt = Some(Prompt::Metadata {
                    media_id,
                    media_type,
                });
                app.input.clear();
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
        KeyCode::Char('+') | KeyCode::Char('=') if app.view == View::Library => app
            .with_selected_library(|db, item| {
                db.increment_progress(item.library_id, 1.0)
                    .map_err(|e| e.to_string())?;
                Ok("Progress increased".into())
            }),
        KeyCode::Char('-') if app.view == View::Library => app.with_selected_library(|db, item| {
            db.decrement_progress(item.library_id, 1.0)
                .map_err(|e| e.to_string())?;
            Ok("Progress decreased".into())
        }),
        KeyCode::Char('p') if app.view == View::Library => app.prompt(Prompt::Progress),
        KeyCode::Char('t') if app.view == View::Library => app.prompt(Prompt::Total),
        KeyCode::Char('r') if app.view == View::Library => app.with_selected_library(|db, item| {
            db.reset_progress(item.library_id)
                .map_err(|e| e.to_string())?;
            Ok("Progress reset".into())
        }),
        KeyCode::Char('s') if app.view == View::Library => app.with_selected_library(|db, item| {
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
        KeyCode::Char('C') if app.view == View::Library => app.with_selected_library(|db, item| {
            db.mark_completed(item.library_id)
                .map_err(|e| e.to_string())?;
            Ok("Marked completed".into())
        }),
        KeyCode::Char('P') if app.view == View::Library => app.with_selected_library(|db, item| {
            db.mark_as_planned(item.library_id)
                .map_err(|e| e.to_string())?;
            Ok("Moved to planned".into())
        }),
        KeyCode::Char('f') if app.view == View::Library => app.with_selected_library(|db, item| {
            db.update_favorite(item.library_id, !item.is_favorite)
                .map_err(|e| e.to_string())?;
            Ok(if item.is_favorite {
                "Removed favorite".into()
            } else {
                "Added favorite".into()
            })
        }),
        KeyCode::Char('v') if app.view == View::Library => app.prompt(Prompt::Score),
        KeyCode::Char('n') if app.view == View::Library => app.prompt(Prompt::Notes),
        KeyCode::Char('b') if app.view == View::Library => app.prompt(Prompt::Dates),
        KeyCode::Char('F') => {
            app.favorites_only = !app.favorites_only;
            app.query = None;
            app.view = View::Library;
            app.selected = 0;
        }
        KeyCode::Char('x') if app.view == View::Library || app.view == View::Catalog => {
            app.type_filter = match app.type_filter.as_deref() {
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
        KeyCode::Char('h') if app.view == View::Library => {
            app.status_filter = match app.status_filter.as_deref() {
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
        KeyCode::Char('o') if app.view == View::Library => {
            app.sort_by = match app.sort_by.as_str() {
                "updated" => "title",
                "title" => "score",
                "score" => "progress",
                _ => "updated",
            }
            .into();
            app.descending = !app.descending;
        }
        KeyCode::Char('0') => {
            app.query = None;
            app.type_filter = None;
            app.status_filter = None;
            app.favorites_only = false;
            app.sort_by = "updated".into();
            app.selected = 0;
        }
        KeyCode::Char('g') if app.view == View::Dashboard => {
            app.message = match app.backend.database.get_random_media() {
                Ok(Some(item)) => format!("Try: {}", item.title),
                Ok(None) => "Your library is empty".into(),
                Err(e) => e.to_string(),
            };
        }
        _ => {}
    }
    false
}

fn draw(frame: &mut ratatui::Frame<'_>, app: &App) {
    let areas = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(3),
            Constraint::Min(5),
            Constraint::Length(3),
        ])
        .split(frame.area());
    let heading = Line::from(vec![
        Span::styled(
            " NITROTRACK ",
            Style::default()
                .fg(Color::Cyan)
                .add_modifier(Modifier::BOLD),
        ),
        Span::raw("  1 Dashboard   2 Library   3 Catalog"),
    ]);
    frame.render_widget(
        Paragraph::new(heading).block(Block::default().borders(Borders::BOTTOM)),
        areas[0],
    );
    match app.view {
        View::Dashboard => draw_dashboard(frame, app, areas[1]),
        View::Library => draw_library(frame, app, areas[1]),
        View::Catalog => draw_catalog(frame, app, areas[1]),
    }
    let help = match app.view {
        View::Dashboard => "g random pick · Tab/1/2/3 navigate · q quit",
        View::Library => {
            "a add · / search · x type · h status · F favorites · o sort · p progress · +/- step · t total · s status · C complete · P planned · v score · f favorite · n notes · b dates · d remove · X clear library · 0 reset filters"
        }
        View::Catalog => {
            "a add · / search · x type · c add to library · e rename · u set cover · i open cover · m edit details · z remove details · D delete media · q quit"
        }
    };
    let footer = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Length(1), Constraint::Length(1)])
        .split(areas[2]);
    frame.render_widget(
        Paragraph::new(help).style(Style::default().fg(Color::DarkGray)),
        footer[0],
    );
    frame.render_widget(
        Paragraph::new(app.message.as_str()).style(Style::default().fg(Color::Yellow)),
        footer[1],
    );
    if let Some(prompt) = &app.prompt {
        let (label, hint) = match prompt {
            Prompt::Search => ("Search", "type a title; empty clears the search"),
            Prompt::AddType => ("Add media", "anime / manga / novel / movie / game"),
            Prompt::AddTitle(_) => ("Title", "enter a title"),
            Prompt::AddYear { .. } => ("Release year", "enter a year or leave empty"),
            Prompt::Rename { .. } => ("Rename media", "enter the new title"),
            Prompt::Cover { .. } => ("Cover photo", "enter an image file path or URL; empty keeps the current cover"),
            Prompt::Metadata { media_type, .. } => (
                "Media details",
                match media_type.as_str() {
                    "anime" => "episodes,duration,season",
                    "manga" => "chapters,volumes,status",
                    "novel" => "format,chapters,volumes,pages",
                    "game" => "developer,platform,mode",
                    _ => "no details",
                },
            ),
            Prompt::ClearLibrary => ("Clear library?", "type CLEAR to remove every library entry"),
            Prompt::Progress => ("Current progress", "enter a number"),
            Prompt::Total => ("Total progress", "enter a number or leave empty to clear"),
            Prompt::Score => ("Score", "0–10, empty clears the score"),
            Prompt::Notes => ("Notes", "enter notes; empty clears them"),
            Prompt::Dates => ("Dates", "start date,finish date (YYYY-MM-DD)"),
        };
        let area = centered_rect(70, 7, frame.area());
        frame.render_widget(Clear, area);
        frame.render_widget(
            Paragraph::new(vec![
                Line::from(hint),
                Line::from(app.input.as_str()),
                Line::from("Enter: save    Esc: cancel"),
            ])
            .block(Block::default().title(label).borders(Borders::ALL))
            .wrap(Wrap { trim: true }),
            area,
        );
    }
}

fn draw_dashboard(frame: &mut ratatui::Frame<'_>, app: &App, area: Rect) {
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
    let recent = db.get_recently_updated(6).unwrap_or_default();
    let continuing = db.get_continue_items(6).unwrap_or_default();
    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(4),
            Constraint::Length(4),
            Constraint::Min(4),
        ])
        .split(area);
    let stats_text = format!(
        "Items  {}     Completed  {}     In progress  {}     Favorites  {}     Average score  {}",
        total,
        completed,
        in_progress,
        favorites,
        average
            .map(|x| format!("{x:.1}"))
            .unwrap_or_else(|| "—".into())
    );
    frame.render_widget(
        Paragraph::new(stats_text)
            .block(Block::default().title(" Overview ").borders(Borders::ALL)),
        chunks[0],
    );
    let type_counts = type_counts
        .iter()
        .map(|(kind, count)| format!("{kind}: {count}"))
        .collect::<Vec<_>>()
        .join("     ");
    let status_counts = status_counts
        .iter()
        .map(|(status, count)| format!("{}: {count}", status.replace('_', " ")))
        .collect::<Vec<_>>()
        .join("     ");
    frame.render_widget(
        Paragraph::new(vec![Line::from(type_counts), Line::from(status_counts)]).block(
            Block::default()
                .title(" By type and status ")
                .borders(Borders::ALL),
        ),
        chunks[1],
    );
    let columns = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Percentage(50), Constraint::Percentage(50)])
        .split(chunks[2]);
    let recent_text = recent
        .iter()
        .map(|item| format!("{}  ·  {}", item.title, item.status.replace('_', " ")))
        .collect::<Vec<_>>()
        .join("\n");
    let continue_text = continuing
        .iter()
        .map(|item| {
            format!(
                "{}  ·  {}",
                item.title,
                item.percentage
                    .map(|x| format!("{x}%"))
                    .unwrap_or_else(|| format!("{}", item.progress))
            )
        })
        .collect::<Vec<_>>()
        .join("\n");
    frame.render_widget(
        Paragraph::new(recent_text).block(
            Block::default()
                .title(" Recently updated ")
                .borders(Borders::ALL),
        ),
        columns[0],
    );
    frame.render_widget(
        Paragraph::new(continue_text)
            .block(Block::default().title(" Continue ").borders(Borders::ALL)),
        columns[1],
    );
}

fn draw_library(frame: &mut ratatui::Frame<'_>, app: &App, area: Rect) {
    let selected = app.selected_library();
    let rows = app.library.iter().enumerate().map(|(index, item)| {
        let progress = match (item.total_progress, item.progress_unit.as_deref()) {
            (Some(total), Some(unit)) => format!("{}/{} {}", item.progress, total, unit),
            (_, Some(unit)) => format!("{} {}", item.progress, unit),
            _ => format!("{}", item.progress),
        };
        let score = item
            .score
            .map(|s| format!("{s:.1}"))
            .unwrap_or_else(|| "—".into());
        let favorite = if item.is_favorite { "★" } else { "" };
        let style = if index == app.selected {
            Style::default().fg(Color::Black).bg(Color::Cyan)
        } else {
            Style::default()
        };
        Row::new(vec![
            Cell::from(item.title.clone()),
            Cell::from(item.media_type.clone()),
            Cell::from(item.status.replace('_', " ")),
            Cell::from(progress),
            Cell::from(score),
            Cell::from(favorite),
        ])
        .style(style)
    });
    let table = Table::new(
        rows,
        [
            Constraint::Percentage(36),
            Constraint::Length(9),
            Constraint::Percentage(19),
            Constraint::Percentage(18),
            Constraint::Length(7),
            Constraint::Length(3),
        ],
    )
    .header(
        Row::new(["Title", "Type", "Status", "Progress", "Score", "★"])
            .style(Style::default().add_modifier(Modifier::BOLD)),
    )
    .block(
        Block::default()
            .title(format!(
                " Library · {} items · {} sort{} ",
                app.library.len(),
                app.sort_by,
                if app.descending { " ↓" } else { " ↑" }
            ))
            .borders(Borders::ALL),
    );
    let columns = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Percentage(70), Constraint::Percentage(30)])
        .split(area);
    frame.render_widget(table, columns[0]);
    let detail = selected.map(|item| {
        let stored = app.backend.database.get_library_item(item.library_id).ok().flatten().unwrap_or(item.clone());
        let completion = app.backend.database.get_completion_percentage(item.library_id).ok().flatten().map(|n| format!("{n}%")).unwrap_or_else(|| "—".into());
        format!("{}\n{} · {}\n\nProgress: {} / {} {}\nComplete: {}\nScore: {}\nFavorite: {}\nNotes: {}",
            stored.title, stored.media_type, stored.status.replace('_', " "), stored.progress,
            stored.total_progress.map(|n| n.to_string()).unwrap_or_else(|| "?".into()),
            stored.progress_unit.as_deref().unwrap_or(""), completion,
            stored.score.map(|n| format!("{n:.1}")).unwrap_or_else(|| "—".into()),
            if stored.is_favorite { "yes" } else { "no" }, stored.notes.as_deref().unwrap_or("—"))
    }).unwrap_or_else(|| "Select an item to see its details".into());
    frame.render_widget(
        Paragraph::new(detail).wrap(Wrap { trim: true }).block(
            Block::default()
                .title(" Selected item ")
                .borders(Borders::ALL),
        ),
        columns[1],
    );
}

fn draw_catalog(frame: &mut ratatui::Frame<'_>, app: &App, area: Rect) {
    let rows = app
        .catalog
        .iter()
        .enumerate()
        .map(|(index, (id, kind, title))| {
            let in_library = app.backend.database.is_in_library(*id).unwrap_or(false);
            let style = if index == app.selected {
                Style::default().fg(Color::Black).bg(Color::Cyan)
            } else {
                Style::default()
            };
            Row::new(vec![
                Cell::from(title.clone()),
                Cell::from(kind.clone()),
                Cell::from(if in_library {
                    "In library"
                } else {
                    "Available"
                }),
            ])
            .style(style)
        });
    let table = Table::new(
        rows,
        [
            Constraint::Percentage(60),
            Constraint::Percentage(20),
            Constraint::Percentage(20),
        ],
    )
    .header(
        Row::new(["Title", "Type", "Library"]).style(Style::default().add_modifier(Modifier::BOLD)),
    )
    .block(
        Block::default()
            .title(format!(" Media catalog · {} items ", app.catalog.len()))
            .borders(Borders::ALL),
    );
    let columns = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Percentage(70), Constraint::Percentage(30)])
        .split(area);
    frame.render_widget(table, columns[0]);
    let details = app
        .selected_catalog()
        .map(|(id, kind, title)| {
            let in_library = app.backend.database.is_in_library(id).unwrap_or(false);
            let info = match kind.as_str() {
                "anime" => format!("{:?}", app.backend.database.get_anime(id).ok().flatten()),
                "manga" => format!("{:?}", app.backend.database.get_manga(id).ok().flatten()),
                "novel" => format!("{:?}", app.backend.database.get_novel(id).ok().flatten()),
                "game" => format!("{:?}", app.backend.database.get_game(id).ok().flatten()),
                _ => "No extra details".into(),
            };
            let exists = app.backend.database.media_exists(id).unwrap_or(false);
            format!(
                "{title}\nType: {kind}\nExists: {}\nIn library: {}\n\nDetails\n{info}",
                if exists { "yes" } else { "no" },
                if in_library { "yes" } else { "no" }
            )
        })
        .unwrap_or_else(|| "Select media to see its details".into());
    frame.render_widget(
        Paragraph::new(details).wrap(Wrap { trim: true }).block(
            Block::default()
                .title(" Media details ")
                .borders(Borders::ALL),
        ),
        columns[1],
    );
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

fn nonempty(value: &str) -> Option<&str> {
    let value = value.trim();
    (!value.is_empty()).then_some(value)
}
