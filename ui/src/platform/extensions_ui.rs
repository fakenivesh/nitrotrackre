use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
    process::{Command, Stdio},
    sync::mpsc::{self, Receiver, Sender, TryRecvError},
};

use backend::{
    Backend,
    database::InstalledExtension,
    extensions::{
        AnimeTorrent, AnimeTorrentSearchOptions, AnimeTorrentSmartSearchOptions, ChapterDetails,
        EpisodeDetails, EpisodeServer, LoadedExtension, MangaSearchOptions, MangaSearchResult,
        OnlineStreamSearchOptions, OnlineStreamSearchResult, VideoSource, build_extension_media,
        clear_all_manga_cache, delete_extension_manga_cache, delete_manga_chapter_cache,
        download_manga_chapter_pages, install_extension, is_manga_chapter_cached, load_extension,
        manga_chapter_dir, manifest, uninstall_extension,
    },
};
use crossterm::event::{KeyCode, KeyEvent};
use ratatui::{
    Frame,
    layout::Rect,
    style::{Modifier, Style},
    text::Line,
    widgets::{Clear, List, ListItem, ListState, Paragraph, Wrap},
};

use super::{
    manga_reader::{MangaReaderState, ReaderMode},
    theme::Theme,
};

pub enum ExtModal {
    Manager {
        extensions: Vec<InstalledExtension>,
        selected: usize,
    },
    InstallInput {
        input: String,
    },
    PrefInput {
        extension_id: String,
        hint: String,
        input: String,
    },
    SelectExtension {
        media_id: i64,
        media_type: String,
        title: String,
        year: Option<i32>,
        progress: f64,
        extensions: Vec<InstalledExtension>,
        selected: usize,
    },
    Loading {
        title: String,
        status: String,
    },
    StreamSearchResults {
        ctx: ActionContext,
        results: Vec<OnlineStreamSearchResult>,
        selected: usize,
    },
    EpisodeList {
        ctx: ActionContext,
        episodes: Vec<EpisodeDetails>,
        selected: usize,
    },
    ServerOrSourcePicker {
        ctx: ActionContext,
        episode: EpisodeDetails,
        servers: Vec<String>,
        server_result: Option<EpisodeServer>,
        selected: usize,
    },
    MangaSearchResults {
        ctx: ActionContext,
        results: Vec<MangaSearchResult>,
        selected: usize,
    },
    ChapterList {
        ctx: ActionContext,
        chapters: Vec<ChapterDetails>,
        selected: usize,
    },
    MangaReader {
        ctx: ActionContext,
        chapters: Vec<ChapterDetails>,
        chapter_idx: usize,
        chapter_dir: PathBuf,
        reader: MangaReaderState,
    },
    TorrentResults {
        ctx: ActionContext,
        torrents: Vec<AnimeTorrent>,
        selected: usize,
    },
    CustomSearchQuery {
        ctx: ActionContext,
        input: String,
    },
    ConfirmProgress {
        media_id: i64,
        title: String,
        label: String,
        new_progress: Option<f64>,
    },
}

#[derive(Clone)]
pub struct ActionContext {
    pub media_id: i64,
    pub title: String,
    pub year: Option<i32>,
    pub progress: f64,
    pub extension: InstalledExtension,
    pub loaded: LoadedExtension,
}

pub enum ExtWorkerResult {
    Installed(Result<InstalledExtension, String>),
    StreamSearch {
        ctx: ActionContext,
        result: Result<Vec<OnlineStreamSearchResult>, String>,
    },
    Episodes {
        ctx: ActionContext,
        result: Result<Vec<EpisodeDetails>, String>,
    },
    EpisodeServer {
        ctx: ActionContext,
        episode: EpisodeDetails,
        result: Result<EpisodeServer, String>,
    },
    MangaSearch {
        ctx: ActionContext,
        result: Result<Vec<MangaSearchResult>, String>,
    },
    Chapters {
        ctx: ActionContext,
        result: Result<Vec<ChapterDetails>, String>,
    },
    ChapterOpened {
        ctx: ActionContext,
        chapters: Vec<ChapterDetails>,
        chapter_idx: usize,
        result: Result<PathBuf, String>,
    },
    ChapterPrefetched {
        extension_id: String,
        chapter_id: String,
        chapter_label: String,
        result: Result<PathBuf, String>,
    },
    Torrents {
        ctx: ActionContext,
        result: Result<Vec<AnimeTorrent>, String>,
    },
    MagnetResolved {
        torrent: AnimeTorrent,
        result: Result<String, String>,
    },
}

pub struct ExtensionsUi {
    pub modal: Option<ExtModal>,
    tx: Sender<ExtWorkerResult>,
    rx: Receiver<ExtWorkerResult>,
    prefetching: Option<(String, String)>,
    prefetched: HashSet<(String, String)>,
    chapter_positions: HashMap<(String, String), (ReaderMode, u32, usize)>,
}

pub enum MangaRenderTarget {
    File {
        path: PathBuf,
        area: Rect,
        key: u64,
    },
    Strip {
        area: Rect,
        slice_h: u32,
        key: u64,
    },
}

impl ExtensionsUi {
    pub fn new() -> Self {
        let (tx, rx) = mpsc::channel();
        Self {
            modal: None,
            tx,
            rx,
            prefetching: None,
            prefetched: HashSet::new(),
            chapter_positions: HashMap::new(),
        }
    }

    pub fn is_open(&self) -> bool {
        self.modal.is_some()
    }

    pub fn is_reader_open(&self) -> bool {
        matches!(self.modal, Some(ExtModal::MangaReader { .. }))
    }

    pub fn is_busy(&self) -> bool {
        matches!(self.modal, Some(ExtModal::Loading { .. })) || self.prefetching.is_some()
    }

    pub fn active_manga_target(
        &mut self,
        frame_area: Rect,
        term_cols: u16,
        term_rows: u16,
        term_px_w: u16,
        term_px_h: u16,
    ) -> Option<MangaRenderTarget> {
        let Some(ExtModal::MangaReader { reader, .. }) = &mut self.modal else {
            return None;
        };
        let area =
            reader.strip_viewport_rect(frame_area, term_cols, term_rows, term_px_w, term_px_h);
        if area.width <= 2 || area.height <= 2 {
            return None;
        }
        match reader.mode {
            ReaderMode::Page => {
                let path = reader.pages.get(reader.page_idx)?.clone();
                Some(MangaRenderTarget::File {
                    path,
                    area,
                    key: reader.render_key(),
                })
            }
            ReaderMode::Strip => {
                let slice_h =
                    reader.strip_slice_height(area, term_cols, term_rows, term_px_w, term_px_h);
                Some(MangaRenderTarget::Strip {
                    area,
                    slice_h,
                    key: reader.render_key(),
                })
            }
        }
    }

    pub fn render_active_strip_rgb(
        &mut self,
        slice_h: u32,
    ) -> Result<Option<(u32, u32, &[u8])>, String> {
        let Some(ExtModal::MangaReader { reader, .. }) = &mut self.modal else {
            return Ok(None);
        };
        Ok(Some(reader.render_strip_rgb(slice_h)?))
    }

    pub fn open_manager(&mut self, backend: &Backend) -> String {
        match backend.database.list_extensions(None) {
            Ok(extensions) => {
                self.modal = Some(ExtModal::Manager {
                    extensions,
                    selected: 0,
                });
                "Extension manager".into()
            }
            Err(err) => format!("Failed to list extensions: {err}"),
        }
    }

    pub fn open_media_actions(
        &mut self,
        backend: &Backend,
        media_id: i64,
        media_type: String,
        title: String,
        year: Option<i32>,
        progress: f64,
    ) -> String {
        let allowed_types: &[&str] = match media_type.as_str() {
            "anime" => &["onlinestream-provider", "anime-torrent-provider"],
            "manga" => &["manga-provider"],
            _ => {
                return format!("Seanime extensions only support anime and manga (not {media_type})");
            }
        };

        let all = match backend.database.list_extensions(None) {
            Ok(list) => list,
            Err(err) => return format!("Failed to load extensions: {err}"),
        };

        let matching: Vec<InstalledExtension> = all
            .into_iter()
            .filter(|ext| ext.enabled && allowed_types.contains(&ext.ext_type.as_str()))
            .collect();

        if matching.is_empty() {
            return "No enabled matching Seanime extensions installed. Press E to install one.".into();
        }

        self.modal = Some(ExtModal::SelectExtension {
            media_id,
            media_type,
            title,
            year,
            progress,
            extensions: matching,
            selected: 0,
        });
        "Choose a Seanime extension".into()
    }

    pub fn poll(&mut self, backend: &Backend) -> Option<String> {
        let mut message = None;
        loop {
            match self.rx.try_recv() {
                Ok(event) => {
                    message = Some(self.handle_worker_result(backend, event));
                }
                Err(TryRecvError::Empty | TryRecvError::Disconnected) => break,
            }
        }
        message
    }

    fn handle_worker_result(&mut self, backend: &Backend, event: ExtWorkerResult) -> String {
        match event {
            ExtWorkerResult::Installed(Ok(ext)) => {
                let name = ext.name.clone();
                let _ = self.open_manager(backend);
                format!("Installed Seanime extension: {name} ({})", ext.ext_type)
            }
            ExtWorkerResult::Installed(Err(err)) => {
                let _ = self.open_manager(backend);
                format!("Install failed: {err}")
            }
            ExtWorkerResult::StreamSearch { ctx, result } => match result {
                Ok(results) if results.is_empty() => {
                    self.modal = Some(ExtModal::CustomSearchQuery {
                        ctx,
                        input: String::new(),
                    });
                    "No results found — enter another search query".into()
                }
                Ok(results) => {
                    let count = results.len();
                    self.modal = Some(ExtModal::StreamSearchResults {
                        ctx,
                        results,
                        selected: 0,
                    });
                    format!("Found {count} stream matches")
                }
                Err(err) => {
                    self.modal = None;
                    format!("Search failed: {err}")
                }
            },
            ExtWorkerResult::Episodes { ctx, result } => match result {
                Ok(episodes) if episodes.is_empty() => {
                    self.modal = None;
                    "Provider returned 0 episodes".into()
                }
                Ok(episodes) => {
                    let target = (ctx.progress.floor() as i32) + 1;
                    let selected = episodes
                        .iter()
                        .position(|ep| ep.number >= target)
                        .unwrap_or(0);
                    let count = episodes.len();
                    self.modal = Some(ExtModal::EpisodeList {
                        ctx,
                        episodes,
                        selected,
                    });
                    format!("Loaded {count} episodes")
                }
                Err(err) => {
                    self.modal = None;
                    format!("Failed to load episodes: {err}")
                }
            },
            ExtWorkerResult::EpisodeServer {
                ctx,
                episode,
                result,
            } => match result {
                Ok(server_res) => {
                    if server_res.video_sources.is_empty() {
                        self.modal = None;
                        return "Server returned no video sources".into();
                    }
                    if server_res.video_sources.len() == 1 {
                        let source = server_res.video_sources[0].clone();
                        return self.launch_video_and_confirm(&ctx, &episode, &server_res, &source);
                    }
                    self.modal = Some(ExtModal::ServerOrSourcePicker {
                        ctx,
                        episode,
                        servers: Vec::new(),
                        server_result: Some(server_res),
                        selected: 0,
                    });
                    "Select a video quality/source".into()
                }
                Err(err) => {
                    self.modal = None;
                    format!("Failed to resolve stream: {err}")
                }
            },
            ExtWorkerResult::MangaSearch { ctx, result } => match result {
                Ok(results) if results.is_empty() => {
                    self.modal = Some(ExtModal::CustomSearchQuery {
                        ctx,
                        input: String::new(),
                    });
                    "No manga matches found — enter another search query".into()
                }
                Ok(results) => {
                    let count = results.len();
                    self.modal = Some(ExtModal::MangaSearchResults {
                        ctx,
                        results,
                        selected: 0,
                    });
                    format!("Found {count} manga matches")
                }
                Err(err) => {
                    self.modal = None;
                    format!("Manga search failed: {err}")
                }
            },
            ExtWorkerResult::Chapters { ctx, result } => match result {
                Ok(chapters) if chapters.is_empty() => {
                    self.modal = None;
                    "Provider returned 0 chapters".into()
                }
                Ok(chapters) => {
                    let target = ctx.progress.floor() + 1.0;
                    let selected = chapters
                        .iter()
                        .position(|ch| {
                            ch.chapter
                                .parse::<f64>()
                                .map(|n| n >= target)
                                .unwrap_or(false)
                        })
                        .unwrap_or(0);
                    let count = chapters.len();
                    self.modal = Some(ExtModal::ChapterList {
                        ctx,
                        chapters,
                        selected,
                    });
                    format!("Loaded {count} chapters")
                }
                Err(err) => {
                    self.modal = None;
                    format!("Failed to load chapters: {err}")
                }
            },
            ExtWorkerResult::ChapterOpened {
                ctx,
                chapters,
                chapter_idx,
                result,
            } => match result {
                Ok(dir) => {
                    let pages = collect_sorted_pages(&dir);
                    if pages.is_empty() {
                        self.modal = Some(ExtModal::ChapterList {
                            ctx,
                            chapters,
                            selected: chapter_idx,
                        });
                        return "Downloaded 0 readable image pages for this chapter".into();
                    }
                    let count = pages.len();
                    let ch_label = chapters
                        .get(chapter_idx)
                        .map(|c| c.chapter.clone())
                        .unwrap_or_default();
                    let mut reader = MangaReaderState::new(pages);
                    if let Some(ch) = chapters.get(chapter_idx) {
                        if let Some(&(mode, scroll_y, page_idx)) =
                            self.chapter_positions.get(&(ctx.extension.id.clone(), ch.id.clone()))
                        {
                            reader.mode = mode;
                            reader.scroll_y = scroll_y;
                            reader.page_idx = page_idx.min(reader.pages.len().saturating_sub(1));
                        }
                    }
                    let mode_label = match reader.mode {
                        ReaderMode::Strip => "scroll mode",
                        ReaderMode::Page => "page mode",
                    };
                    self.prefetched
                        .insert((ctx.extension.id.clone(), chapters[chapter_idx].id.clone()));
                    self.maybe_prefetch_next_chapter(&ctx, &chapters, chapter_idx);
                    self.modal = Some(ExtModal::MangaReader {
                        ctx,
                        chapters,
                        chapter_idx,
                        chapter_dir: dir,
                        reader,
                    });
                    format!("Reading Chapter {ch_label} ({count} images · {mode_label})")
                }
                Err(err) => {
                    self.modal = Some(ExtModal::ChapterList {
                        ctx,
                        chapters,
                        selected: chapter_idx,
                    });
                    format!("Failed to fetch chapter pages: {err}")
                }
            },
            ExtWorkerResult::ChapterPrefetched {
                extension_id,
                chapter_id,
                chapter_label,
                result,
            } => {
                if self.prefetching.as_ref() == Some(&(extension_id.clone(), chapter_id.clone())) {
                    self.prefetching = None;
                }
                match result {
                    Ok(_) => {
                        self.prefetched.insert((extension_id, chapter_id));
                        if self.is_reader_open() {
                            format!("Auto-downloaded Chapter {chapter_label}")
                        } else {
                            "Ready".into()
                        }
                    }
                    Err(err) => format!("Next chapter auto-download failed: {err}"),
                }
            }
            ExtWorkerResult::Torrents { ctx, result } => match result {
                Ok(torrents) if torrents.is_empty() => {
                    self.modal = Some(ExtModal::CustomSearchQuery {
                        ctx,
                        input: String::new(),
                    });
                    "No torrents found — enter another search query".into()
                }
                Ok(torrents) => {
                    let count = torrents.len();
                    self.modal = Some(ExtModal::TorrentResults {
                        ctx,
                        torrents,
                        selected: 0,
                    });
                    format!("Found {count} torrents")
                }
                Err(err) => {
                    self.modal = None;
                    format!("Torrent search failed: {err}")
                }
            },
            ExtWorkerResult::MagnetResolved { torrent, result } => {
                self.modal = None;
                match result {
                    Ok(magnet) => {
                        let copied = copy_to_clipboard(&magnet);
                        let opened = open_with_xdg(&magnet);
                        format!(
                            "Torrent: {} | {} | {}",
                            torrent.name,
                            if opened { "sent to xdg-open" } else { "xdg-open failed" },
                            if copied { "magnet copied" } else { &magnet }
                        )
                    }
                    Err(err) => format!("Failed to get magnet link: {err}"),
                }
            }
        }
    }

    fn launch_video_and_confirm(
        &mut self,
        ctx: &ActionContext,
        episode: &EpisodeDetails,
        server_res: &EpisodeServer,
        source: &VideoSource,
    ) -> String {
        let mut cmd = Command::new("mpv");
        cmd.arg(&source.url);
        let media_title = format!("{} - Ep {}", ctx.title, episode.number);
        cmd.arg(format!("--force-media-title={media_title}"));

        if !server_res.headers.is_empty() {
            let fields = server_res
                .headers
                .iter()
                .map(|(k, v)| format!("{k}: {v}"))
                .collect::<Vec<_>>()
                .join(",");
            cmd.arg(format!("--http-header-fields={fields}"));
        }
        for sub in &source.subtitles {
            if !sub.url.is_empty() {
                cmd.arg(format!("--sub-file={}", sub.url));
            }
        }

        cmd.stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());

        match cmd.spawn() {
            Ok(_) => {
                self.modal = Some(ExtModal::ConfirmProgress {
                    media_id: ctx.media_id,
                    title: ctx.title.clone(),
                    label: format!("Episode {}", episode.number),
                    new_progress: Some(f64::from(episode.number)),
                });
                format!("Launched mpv for {media_title} ({})", source.quality)
            }
            Err(err) => {
                self.modal = None;
                format!("Could not start mpv ({err}). Stream URL: {}", source.url)
            }
        }
    }

    pub fn handle_key(&mut self, backend: &Backend, key: KeyEvent) -> Option<String> {
        let modal = self.modal.take()?;
        match modal {
            ExtModal::Manager {
                mut extensions,
                mut selected,
            } => match key.code {
                KeyCode::Esc | KeyCode::Char('q') | KeyCode::Char('E') => None,
                KeyCode::Down | KeyCode::Char('j') => {
                    selected = (selected + 1).min(extensions.len().saturating_sub(1));
                    self.modal = Some(ExtModal::Manager {
                        extensions,
                        selected,
                    });
                    None
                }
                KeyCode::Up | KeyCode::Char('k') => {
                    selected = selected.saturating_sub(1);
                    self.modal = Some(ExtModal::Manager {
                        extensions,
                        selected,
                    });
                    None
                }
                KeyCode::Char('i') => {
                    self.modal = Some(ExtModal::InstallInput {
                        input: String::new(),
                    });
                    None
                }
                KeyCode::Char(' ') | KeyCode::Enter => {
                    if let Some(ext) = extensions.get_mut(selected) {
                        let next = !ext.enabled;
                        match backend.database.set_extension_enabled(&ext.id, next) {
                            Ok(_) => {
                                ext.enabled = next;
                                let status = if next { "enabled" } else { "disabled" };
                                let msg = format!("{} {status}", ext.name);
                                self.modal = Some(ExtModal::Manager {
                                    extensions,
                                    selected,
                                });
                                return Some(msg);
                            }
                            Err(err) => {
                                self.modal = Some(ExtModal::Manager {
                                    extensions,
                                    selected,
                                });
                                return Some(format!("Failed to toggle: {err}"));
                            }
                        }
                    }
                    self.modal = Some(ExtModal::Manager {
                        extensions,
                        selected,
                    });
                    None
                }
                KeyCode::Char('c') => {
                    if let Some(ext) = extensions.get(selected) {
                        let hint = manifest::user_config_hint(&ext.manifest_json);
                        self.modal = Some(ExtModal::PrefInput {
                            extension_id: ext.id.clone(),
                            hint,
                            input: String::new(),
                        });
                        return None;
                    }
                    self.modal = Some(ExtModal::Manager {
                        extensions,
                        selected,
                    });
                    None
                }
                KeyCode::Char('x') => {
                    match clear_all_manga_cache() {
                        Ok(count) => {
                            self.prefetched.clear();
                            self.modal = Some(ExtModal::Manager {
                                extensions,
                                selected,
                            });
                            return Some(format!("Deleted {count} downloaded manga chapter(s)"));
                        }
                        Err(err) => {
                            self.modal = Some(ExtModal::Manager {
                                extensions,
                                selected,
                            });
                            return Some(err);
                        }
                    }
                }
                KeyCode::Char('d') | KeyCode::Backspace => {
                    if let Some(ext) = extensions.get(selected).cloned() {
                        let base_dir = backend::database::extensions_dir();
                        match uninstall_extension(&backend.database, &base_dir, &ext.id) {
                            Ok(_) => {
                                let msg = format!("Uninstalled {}", ext.name);
                                let _ = self.open_manager(backend);
                                return Some(msg);
                            }
                            Err(err) => {
                                self.modal = Some(ExtModal::Manager {
                                    extensions,
                                    selected,
                                });
                                return Some(format!("Uninstall failed: {err}"));
                            }
                        }
                    }
                    self.modal = Some(ExtModal::Manager {
                        extensions,
                        selected,
                    });
                    None
                }
                _ => {
                    self.modal = Some(ExtModal::Manager {
                        extensions,
                        selected,
                    });
                    None
                }
            },

            ExtModal::InstallInput { mut input } => match key.code {
                KeyCode::Esc => Some(self.open_manager(backend)),
                KeyCode::Backspace => {
                    input.pop();
                    self.modal = Some(ExtModal::InstallInput { input });
                    None
                }
                KeyCode::Enter => {
                    let source = input.trim().to_owned();
                    if source.is_empty() {
                        self.modal = Some(ExtModal::InstallInput { input });
                        return Some("Enter a manifest.json URL or file path".into());
                    }
                    let tx = self.tx.clone();
                    let base_dir = backend::database::extensions_dir();
                    self.modal = Some(ExtModal::Loading {
                        title: "Installing extension".into(),
                        status: source.clone(),
                    });
                    std::thread::spawn(move || {
                        let db = backend::database::Database::init();
                        let res = install_extension(&db, &base_dir, &source);
                        let _ = tx.send(ExtWorkerResult::Installed(res));
                    });
                    Some("Downloading and verifying extension…".into())
                }
                KeyCode::Char(ch) => {
                    input.push(ch);
                    self.modal = Some(ExtModal::InstallInput { input });
                    None
                }
                _ => {
                    self.modal = Some(ExtModal::InstallInput { input });
                    None
                }
            },

            ExtModal::PrefInput {
                extension_id,
                hint,
                mut input,
            } => match key.code {
                KeyCode::Esc => Some(self.open_manager(backend)),
                KeyCode::Backspace => {
                    input.pop();
                    self.modal = Some(ExtModal::PrefInput {
                        extension_id,
                        hint,
                        input,
                    });
                    None
                }
                KeyCode::Enter => {
                    if let Some((k, v)) = input.split_once('=') {
                        let key = k.trim();
                        let val = v.trim();
                        if !key.is_empty() {
                            let res = backend
                                .database
                                .set_extension_preference(&extension_id, key, val);
                            let _ = self.open_manager(backend);
                            return Some(match res {
                                Ok(()) => format!("Saved {key} for {extension_id}"),
                                Err(err) => format!("Failed to save preference: {err}"),
                            });
                        }
                    }
                    self.modal = Some(ExtModal::PrefInput {
                        extension_id,
                        hint,
                        input,
                    });
                    Some("Use format key=value".into())
                }
                KeyCode::Char(ch) => {
                    input.push(ch);
                    self.modal = Some(ExtModal::PrefInput {
                        extension_id,
                        hint,
                        input,
                    });
                    None
                }
                _ => {
                    self.modal = Some(ExtModal::PrefInput {
                        extension_id,
                        hint,
                        input,
                    });
                    None
                }
            },

            ExtModal::SelectExtension {
                media_id,
                media_type,
                title,
                year,
                progress,
                extensions,
                mut selected,
            } => match key.code {
                KeyCode::Esc | KeyCode::Char('q') => None,
                KeyCode::Down | KeyCode::Char('j') => {
                    selected = (selected + 1).min(extensions.len().saturating_sub(1));
                    self.modal = Some(ExtModal::SelectExtension {
                        media_id,
                        media_type,
                        title,
                        year,
                        progress,
                        extensions,
                        selected,
                    });
                    None
                }
                KeyCode::Up | KeyCode::Char('k') => {
                    selected = selected.saturating_sub(1);
                    self.modal = Some(ExtModal::SelectExtension {
                        media_id,
                        media_type,
                        title,
                        year,
                        progress,
                        extensions,
                        selected,
                    });
                    None
                }
                KeyCode::Enter | KeyCode::Char('s') => {
                    let force_search = key.code == KeyCode::Char('s');
                    let Some(ext) = extensions.get(selected).cloned() else {
                        return None;
                    };
                    let base_dir = backend::database::extensions_dir();
                    let loaded = match load_extension(&backend.database, &base_dir, &ext) {
                        Ok(l) => l,
                        Err(err) => return Some(format!("Failed to load {}: {err}", ext.name)),
                    };
                    let ctx = ActionContext {
                        media_id,
                        title: title.clone(),
                        year,
                        progress,
                        extension: ext.clone(),
                        loaded: loaded.clone(),
                    };
                    let linked = if force_search {
                        None
                    } else {
                        backend
                            .database
                            .get_extension_media_link(media_id, &ext.id)
                            .ok()
                            .flatten()
                    };
                    self.start_extension_flow(ctx, title, linked.map(|l| l.provider_media_id))
                }
                _ => {
                    self.modal = Some(ExtModal::SelectExtension {
                        media_id,
                        media_type,
                        title,
                        year,
                        progress,
                        extensions,
                        selected,
                    });
                    None
                }
            },

            ExtModal::Loading { title, status } => {
                if key.code == KeyCode::Esc {
                    None
                } else {
                    self.modal = Some(ExtModal::Loading { title, status });
                    None
                }
            }

            ExtModal::StreamSearchResults {
                ctx,
                results,
                mut selected,
            } => match key.code {
                KeyCode::Esc | KeyCode::Char('q') => None,
                KeyCode::Char('f') => {
                    let input = ctx.title.clone();
                    self.modal = Some(ExtModal::CustomSearchQuery { ctx, input });
                    None
                }
                KeyCode::Down | KeyCode::Char('j') => {
                    selected = (selected + 1).min(results.len().saturating_sub(1));
                    self.modal = Some(ExtModal::StreamSearchResults {
                        ctx,
                        results,
                        selected,
                    });
                    None
                }
                KeyCode::Up | KeyCode::Char('k') => {
                    selected = selected.saturating_sub(1);
                    self.modal = Some(ExtModal::StreamSearchResults {
                        ctx,
                        results,
                        selected,
                    });
                    None
                }
                KeyCode::Enter => {
                    if let Some(choice) = results.get(selected).cloned() {
                        let _ = backend.database.set_extension_media_link(
                            ctx.media_id,
                            &ctx.extension.id,
                            &choice.id,
                            Some(&choice.title),
                        );
                        self.spawn_find_episodes(ctx, choice.id);
                    }
                    None
                }
                _ => {
                    self.modal = Some(ExtModal::StreamSearchResults {
                        ctx,
                        results,
                        selected,
                    });
                    None
                }
            },

            ExtModal::EpisodeList {
                ctx,
                episodes,
                mut selected,
            } => match key.code {
                KeyCode::Esc | KeyCode::Char('q') => None,
                KeyCode::Char('s') => {
                    let input = ctx.title.clone();
                    self.modal = Some(ExtModal::CustomSearchQuery { ctx, input });
                    None
                }
                KeyCode::Down | KeyCode::Char('j') => {
                    selected = (selected + 1).min(episodes.len().saturating_sub(1));
                    self.modal = Some(ExtModal::EpisodeList {
                        ctx,
                        episodes,
                        selected,
                    });
                    None
                }
                KeyCode::Up | KeyCode::Char('k') => {
                    selected = selected.saturating_sub(1);
                    self.modal = Some(ExtModal::EpisodeList {
                        ctx,
                        episodes,
                        selected,
                    });
                    None
                }
                KeyCode::PageDown => {
                    selected = (selected + 10).min(episodes.len().saturating_sub(1));
                    self.modal = Some(ExtModal::EpisodeList {
                        ctx,
                        episodes,
                        selected,
                    });
                    None
                }
                KeyCode::PageUp => {
                    selected = selected.saturating_sub(10);
                    self.modal = Some(ExtModal::EpisodeList {
                        ctx,
                        episodes,
                        selected,
                    });
                    None
                }
                KeyCode::Char('g') | KeyCode::Home => {
                    self.modal = Some(ExtModal::EpisodeList {
                        ctx,
                        episodes,
                        selected: 0,
                    });
                    None
                }
                KeyCode::Char('G') | KeyCode::End => {
                    let last = episodes.len().saturating_sub(1);
                    self.modal = Some(ExtModal::EpisodeList {
                        ctx,
                        episodes,
                        selected: last,
                    });
                    None
                }
                KeyCode::Enter => {
                    if let Some(episode) = episodes.get(selected).cloned() {
                        let servers = ctx
                            .loaded
                            .onlinestream_get_settings()
                            .map(|s| s.episode_servers)
                            .unwrap_or_default();
                        if servers.len() > 1 {
                            self.modal = Some(ExtModal::ServerOrSourcePicker {
                                ctx,
                                episode,
                                servers,
                                server_result: None,
                                selected: 0,
                            });
                            return Some("Select a server".into());
                        }
                        let server = servers
                            .into_iter()
                            .next()
                            .unwrap_or_else(|| "default".to_owned());
                        self.spawn_find_episode_server(ctx, episode, server);
                    }
                    None
                }
                _ => {
                    self.modal = Some(ExtModal::EpisodeList {
                        ctx,
                        episodes,
                        selected,
                    });
                    None
                }
            },

            ExtModal::ServerOrSourcePicker {
                ctx,
                episode,
                servers,
                server_result,
                mut selected,
            } => {
                let len = if let Some(sr) = &server_result {
                    sr.video_sources.len()
                } else {
                    servers.len()
                };
                match key.code {
                    KeyCode::Esc | KeyCode::Char('q') => None,
                    KeyCode::Down | KeyCode::Char('j') => {
                        selected = (selected + 1).min(len.saturating_sub(1));
                        self.modal = Some(ExtModal::ServerOrSourcePicker {
                            ctx,
                            episode,
                            servers,
                            server_result,
                            selected,
                        });
                        None
                    }
                    KeyCode::Up | KeyCode::Char('k') => {
                        selected = selected.saturating_sub(1);
                        self.modal = Some(ExtModal::ServerOrSourcePicker {
                            ctx,
                            episode,
                            servers,
                            server_result,
                            selected,
                        });
                        None
                    }
                    KeyCode::Enter => {
                        if let Some(sr) = server_result {
                            if let Some(source) = sr.video_sources.get(selected).cloned() {
                                return Some(
                                    self.launch_video_and_confirm(&ctx, &episode, &sr, &source),
                                );
                            }
                        } else if let Some(srv) = servers.get(selected).cloned() {
                            self.spawn_find_episode_server(ctx, episode, srv);
                        }
                        None
                    }
                    _ => {
                        self.modal = Some(ExtModal::ServerOrSourcePicker {
                            ctx,
                            episode,
                            servers,
                            server_result,
                            selected,
                        });
                        None
                    }
                }
            }

            ExtModal::MangaSearchResults {
                ctx,
                results,
                mut selected,
            } => match key.code {
                KeyCode::Esc | KeyCode::Char('q') => None,
                KeyCode::Char('f') => {
                    let input = ctx.title.clone();
                    self.modal = Some(ExtModal::CustomSearchQuery { ctx, input });
                    None
                }
                KeyCode::Down | KeyCode::Char('j') => {
                    selected = (selected + 1).min(results.len().saturating_sub(1));
                    self.modal = Some(ExtModal::MangaSearchResults {
                        ctx,
                        results,
                        selected,
                    });
                    None
                }
                KeyCode::Up | KeyCode::Char('k') => {
                    selected = selected.saturating_sub(1);
                    self.modal = Some(ExtModal::MangaSearchResults {
                        ctx,
                        results,
                        selected,
                    });
                    None
                }
                KeyCode::Enter => {
                    if let Some(choice) = results.get(selected).cloned() {
                        let _ = backend.database.set_extension_media_link(
                            ctx.media_id,
                            &ctx.extension.id,
                            &choice.id,
                            Some(&choice.title),
                        );
                        self.spawn_find_chapters(ctx, choice.id);
                    }
                    None
                }
                _ => {
                    self.modal = Some(ExtModal::MangaSearchResults {
                        ctx,
                        results,
                        selected,
                    });
                    None
                }
            },

            ExtModal::ChapterList {
                ctx,
                chapters,
                mut selected,
            } => match key.code {
                KeyCode::Esc | KeyCode::Char('q') => None,
                KeyCode::Char('s') => {
                    let input = ctx.title.clone();
                    self.modal = Some(ExtModal::CustomSearchQuery { ctx, input });
                    None
                }
                KeyCode::Down | KeyCode::Char('j') => {
                    selected = (selected + 1).min(chapters.len().saturating_sub(1));
                    self.modal = Some(ExtModal::ChapterList {
                        ctx,
                        chapters,
                        selected,
                    });
                    None
                }
                KeyCode::Up | KeyCode::Char('k') => {
                    selected = selected.saturating_sub(1);
                    self.modal = Some(ExtModal::ChapterList {
                        ctx,
                        chapters,
                        selected,
                    });
                    None
                }
                KeyCode::PageDown => {
                    selected = (selected + 10).min(chapters.len().saturating_sub(1));
                    self.modal = Some(ExtModal::ChapterList {
                        ctx,
                        chapters,
                        selected,
                    });
                    None
                }
                KeyCode::PageUp => {
                    selected = selected.saturating_sub(10);
                    self.modal = Some(ExtModal::ChapterList {
                        ctx,
                        chapters,
                        selected,
                    });
                    None
                }
                KeyCode::Char('g') | KeyCode::Home => {
                    self.modal = Some(ExtModal::ChapterList {
                        ctx,
                        chapters,
                        selected: 0,
                    });
                    None
                }
                KeyCode::Char('G') | KeyCode::End => {
                    let last = chapters.len().saturating_sub(1);
                    self.modal = Some(ExtModal::ChapterList {
                        ctx,
                        chapters,
                        selected: last,
                    });
                    None
                }
                KeyCode::Char('d') | KeyCode::Backspace => {
                    let msg = if let Some(ch) = chapters.get(selected) {
                        self.prefetched
                            .remove(&(ctx.extension.id.clone(), ch.id.clone()));
                        match delete_manga_chapter_cache(&ctx.extension.id, &ch.id) {
                            Ok(true) => format!("Deleted cached Chapter {}", ch.chapter),
                            Ok(false) => format!("Chapter {} is not cached locally", ch.chapter),
                            Err(err) => err,
                        }
                    } else {
                        "No chapter selected".into()
                    };
                    self.modal = Some(ExtModal::ChapterList {
                        ctx,
                        chapters,
                        selected,
                    });
                    Some(msg)
                }
                KeyCode::Char('D') => {
                    let ext_id = ctx.extension.id.clone();
                    self.prefetched.retain(|(id, _)| id != &ext_id);
                    let msg = match delete_extension_manga_cache(&ext_id) {
                        Ok(count) => format!("Deleted {count} downloaded chapter(s) for {}", ctx.extension.name),
                        Err(err) => err,
                    };
                    self.modal = Some(ExtModal::ChapterList {
                        ctx,
                        chapters,
                        selected,
                    });
                    Some(msg)
                }
                KeyCode::Enter => {
                    if !chapters.is_empty() {
                        self.open_or_download_chapter(ctx, chapters, selected);
                    }
                    None
                }
                _ => {
                    self.modal = Some(ExtModal::ChapterList {
                        ctx,
                        chapters,
                        selected,
                    });
                    None
                }
            },

            ExtModal::MangaReader {
                ctx,
                chapters,
                chapter_idx,
                chapter_dir,
                mut reader,
            } => match key.code {
                KeyCode::Esc | KeyCode::Char('q') => {
                    if let Some(ch) = chapters.get(chapter_idx) {
                        self.chapter_positions.insert(
                            (ctx.extension.id.clone(), ch.id.clone()),
                            (reader.mode, reader.scroll_y, reader.page_idx),
                        );
                    }
                    let ch_num = chapters
                        .get(chapter_idx)
                        .map(|c| c.chapter.clone())
                        .unwrap_or_default();
                    let next_num = ch_num.parse::<f64>().ok();
                    self.modal = Some(ExtModal::ConfirmProgress {
                        media_id: ctx.media_id,
                        title: ctx.title,
                        label: format!("Chapter {ch_num}"),
                        new_progress: next_num,
                    });
                    None
                }
                KeyCode::Char('c') => {
                    if let Some(ch) = chapters.get(chapter_idx) {
                        self.chapter_positions.insert(
                            (ctx.extension.id.clone(), ch.id.clone()),
                            (reader.mode, reader.scroll_y, reader.page_idx),
                        );
                    }
                    self.modal = Some(ExtModal::ChapterList {
                        ctx,
                        chapters,
                        selected: chapter_idx,
                    });
                    None
                }
                KeyCode::Char('o') => {
                    let msg = open_manga_dir(&chapter_dir);
                    self.modal = Some(ExtModal::MangaReader {
                        ctx,
                        chapters,
                        chapter_idx,
                        chapter_dir,
                        reader,
                    });
                    Some(msg)
                }
                KeyCode::Char('m') => {
                    reader.toggle_mode();
                    let msg = match reader.mode {
                        ReaderMode::Strip => "Switched to continuous scroll mode".into(),
                        ReaderMode::Page => "Switched to single-page fit mode".into(),
                    };
                    self.modal = Some(ExtModal::MangaReader {
                        ctx,
                        chapters,
                        chapter_idx,
                        chapter_dir,
                        reader,
                    });
                    Some(msg)
                }
                KeyCode::Char('+') | KeyCode::Char('=') => {
                    let (cols, rows, px_w, px_h) = crossterm::terminal::window_size()
                        .map(|d| (d.columns, d.rows, d.width, d.height))
                        .unwrap_or((80, 24, 0, 0));
                    let pct = reader.adjust_width(10, Rect::new(0, 0, cols, rows), cols, rows, px_w, px_h);
                    self.modal = Some(ExtModal::MangaReader {
                        ctx,
                        chapters,
                        chapter_idx,
                        chapter_dir,
                        reader,
                    });
                    Some(format!("Reader width: {pct}%"))
                }
                KeyCode::Char('-') => {
                    let (cols, rows, px_w, px_h) = crossterm::terminal::window_size()
                        .map(|d| (d.columns, d.rows, d.width, d.height))
                        .unwrap_or((80, 24, 0, 0));
                    let pct = reader.adjust_width(-10, Rect::new(0, 0, cols, rows), cols, rows, px_w, px_h);
                    self.modal = Some(ExtModal::MangaReader {
                        ctx,
                        chapters,
                        chapter_idx,
                        chapter_dir,
                        reader,
                    });
                    Some(format!("Reader width: {pct}%"))
                }
                KeyCode::Char('j') | KeyCode::Down => {
                    let mut msg = None;
                    match reader.mode {
                        ReaderMode::Strip => {
                            let step = (reader.last_slice_h / 6).max(80) as i32;
                            if !reader.scroll_by(step, reader.last_slice_h) {
                                msg = Some("End of chapter — press ] for next chapter or q to finish".into());
                            }
                        }
                        ReaderMode::Page => {
                            if reader.page_idx + 1 < reader.pages.len() {
                                reader.page_idx += 1;
                            } else {
                                msg = Some("Last page — press ] for next chapter or q to finish".into());
                            }
                        }
                    }
                    self.modal = Some(ExtModal::MangaReader {
                        ctx,
                        chapters,
                        chapter_idx,
                        chapter_dir,
                        reader,
                    });
                    msg
                }
                KeyCode::Char('k') | KeyCode::Up => {
                    match reader.mode {
                        ReaderMode::Strip => {
                            let step = (reader.last_slice_h / 6).max(80) as i32;
                            reader.scroll_by(-step, reader.last_slice_h);
                        }
                        ReaderMode::Page => {
                            reader.page_idx = reader.page_idx.saturating_sub(1);
                        }
                    }
                    self.modal = Some(ExtModal::MangaReader {
                        ctx,
                        chapters,
                        chapter_idx,
                        chapter_dir,
                        reader,
                    });
                    None
                }
                KeyCode::Right
                | KeyCode::Char('l')
                | KeyCode::Char(' ')
                | KeyCode::PageDown
                | KeyCode::Char('n')
                | KeyCode::Enter => {
                    let mut msg = None;
                    match reader.mode {
                        ReaderMode::Strip => {
                            let step = ((reader.last_slice_h * 3) / 4).max(160) as i32;
                            if !reader.scroll_by(step, reader.last_slice_h) {
                                msg = Some("End of chapter — press ] for next chapter or q to finish".into());
                            }
                        }
                        ReaderMode::Page => {
                            if reader.page_idx + 1 < reader.pages.len() {
                                reader.page_idx += 1;
                            } else {
                                msg = Some("Last page — press ] for next chapter or q to finish".into());
                            }
                        }
                    }
                    self.modal = Some(ExtModal::MangaReader {
                        ctx,
                        chapters,
                        chapter_idx,
                        chapter_dir,
                        reader,
                    });
                    msg
                }
                KeyCode::Left
                | KeyCode::Char('h')
                | KeyCode::Backspace
                | KeyCode::PageUp
                | KeyCode::Char('p') => {
                    match reader.mode {
                        ReaderMode::Strip => {
                            let step = ((reader.last_slice_h * 3) / 4).max(160) as i32;
                            reader.scroll_by(-step, reader.last_slice_h);
                        }
                        ReaderMode::Page => {
                            reader.page_idx = reader.page_idx.saturating_sub(1);
                        }
                    }
                    self.modal = Some(ExtModal::MangaReader {
                        ctx,
                        chapters,
                        chapter_idx,
                        chapter_dir,
                        reader,
                    });
                    None
                }
                KeyCode::Char('g') => {
                    match reader.mode {
                        ReaderMode::Strip => reader.scroll_y = 0,
                        ReaderMode::Page => reader.page_idx = 0,
                    }
                    self.modal = Some(ExtModal::MangaReader {
                        ctx,
                        chapters,
                        chapter_idx,
                        chapter_dir,
                        reader,
                    });
                    None
                }
                KeyCode::Char('G') => {
                    match reader.mode {
                        ReaderMode::Strip => reader.scroll_y = reader.max_scroll_y(reader.last_slice_h),
                        ReaderMode::Page => reader.page_idx = reader.pages.len().saturating_sub(1),
                    }
                    self.modal = Some(ExtModal::MangaReader {
                        ctx,
                        chapters,
                        chapter_idx,
                        chapter_dir,
                        reader,
                    });
                    None
                }
                KeyCode::Char(']') | KeyCode::Char('[') => {
                    if let Some(ch) = chapters.get(chapter_idx) {
                        self.chapter_positions.insert(
                            (ctx.extension.id.clone(), ch.id.clone()),
                            (reader.mode, reader.scroll_y, reader.page_idx),
                        );
                    }
                    let next_step = key.code == KeyCode::Char(']');
                    if let Some(target_idx) = adjacent_chapter_index(&chapters, chapter_idx, next_step) {
                        self.open_or_download_chapter(ctx, chapters, target_idx);
                        return None;
                    }
                    self.modal = Some(ExtModal::MangaReader {
                        ctx,
                        chapters,
                        chapter_idx,
                        chapter_dir,
                        reader,
                    });
                    Some(if next_step {
                        "Already at the latest available chapter".into()
                    } else {
                        "Already at the first available chapter".into()
                    })
                }
                _ => {
                    self.modal = Some(ExtModal::MangaReader {
                        ctx,
                        chapters,
                        chapter_idx,
                        chapter_dir,
                        reader,
                    });
                    None
                }
            },

            ExtModal::TorrentResults {
                ctx,
                torrents,
                mut selected,
            } => match key.code {
                KeyCode::Esc | KeyCode::Char('q') => None,
                KeyCode::Char('f') => {
                    let input = ctx.title.clone();
                    self.modal = Some(ExtModal::CustomSearchQuery { ctx, input });
                    None
                }
                KeyCode::Down | KeyCode::Char('j') => {
                    selected = (selected + 1).min(torrents.len().saturating_sub(1));
                    self.modal = Some(ExtModal::TorrentResults {
                        ctx,
                        torrents,
                        selected,
                    });
                    None
                }
                KeyCode::Up | KeyCode::Char('k') => {
                    selected = selected.saturating_sub(1);
                    self.modal = Some(ExtModal::TorrentResults {
                        ctx,
                        torrents,
                        selected,
                    });
                    None
                }
                KeyCode::Enter => {
                    if let Some(torrent) = torrents.get(selected).cloned() {
                        self.spawn_get_magnet(ctx, torrent);
                    }
                    None
                }
                _ => {
                    self.modal = Some(ExtModal::TorrentResults {
                        ctx,
                        torrents,
                        selected,
                    });
                    None
                }
            },

            ExtModal::CustomSearchQuery { ctx, mut input } => match key.code {
                KeyCode::Esc => None,
                KeyCode::Backspace => {
                    input.pop();
                    self.modal = Some(ExtModal::CustomSearchQuery { ctx, input });
                    None
                }
                KeyCode::Enter => {
                    let q = input.trim().to_owned();
                    let query = if q.is_empty() { ctx.title.clone() } else { q };
                    self.start_extension_flow(ctx, query, None)
                }
                KeyCode::Char(ch) => {
                    input.push(ch);
                    self.modal = Some(ExtModal::CustomSearchQuery { ctx, input });
                    None
                }
                _ => {
                    self.modal = Some(ExtModal::CustomSearchQuery { ctx, input });
                    None
                }
            },

            ExtModal::ConfirmProgress {
                media_id,
                title,
                label,
                new_progress,
            } => match key.code {
                KeyCode::Char('y') | KeyCode::Char('Y') | KeyCode::Enter => {
                    if let Ok(Some(item)) = backend.database.get_library_by_media(media_id) {
                        let default_unit = if item.media_type == "anime" { "ep" } else { "ch" };
                        let unit = item.progress_unit.as_deref().unwrap_or(default_unit);
                        let res = match new_progress {
                            Some(val) if val > item.progress => backend.database.update_progress(
                                item.library_id,
                                val,
                                item.total_progress,
                                unit,
                            ),
                            _ => backend.database.increment_progress(item.library_id, 1.0),
                        };
                        return Some(match res {
                            Ok(_) => format!("Updated progress for {title} ({label})"),
                            Err(err) => format!("Failed to update progress: {err}"),
                        });
                    }
                    Some(format!("{title} is not in your library yet (press c to add)"))
                }
                KeyCode::Char('n') | KeyCode::Char('N') | KeyCode::Esc => None,
                _ => {
                    self.modal = Some(ExtModal::ConfirmProgress {
                        media_id,
                        title,
                        label,
                        new_progress,
                    });
                    None
                }
            },
        }
    }

    fn start_extension_flow(
        &mut self,
        ctx: ActionContext,
        query: String,
        linked_id: Option<String>,
    ) -> Option<String> {
        let ext_type = ctx.extension.ext_type.as_str();
        match ext_type {
            "onlinestream-provider" => {
                if let Some(id) = linked_id {
                    self.spawn_find_episodes(ctx, id);
                } else {
                    let tx = self.tx.clone();
                    let loaded = ctx.loaded.clone();
                    let media = build_extension_media(&ctx.title, ctx.year, None);
                    let year = ctx.year.unwrap_or(0);
                    self.modal = Some(ExtModal::Loading {
                        title: ctx.extension.name.clone(),
                        status: format!("Searching streams for '{query}'…"),
                    });
                    std::thread::spawn(move || {
                        let result = loaded.onlinestream_search(&OnlineStreamSearchOptions {
                            media,
                            query,
                            dub: false,
                            year,
                        });
                        let _ = tx.send(ExtWorkerResult::StreamSearch { ctx, result });
                    });
                }
            }
            "manga-provider" => {
                if let Some(id) = linked_id {
                    self.spawn_find_chapters(ctx, id);
                } else {
                    let tx = self.tx.clone();
                    let loaded = ctx.loaded.clone();
                    let year = ctx.year.unwrap_or(0);
                    self.modal = Some(ExtModal::Loading {
                        title: ctx.extension.name.clone(),
                        status: format!("Searching manga for '{query}'…"),
                    });
                    std::thread::spawn(move || {
                        let result = loaded.manga_search(&MangaSearchOptions { query, year });
                        let _ = tx.send(ExtWorkerResult::MangaSearch { ctx, result });
                    });
                }
            }
            "anime-torrent-provider" => {
                let tx = self.tx.clone();
                let loaded = ctx.loaded.clone();
                let media = build_extension_media(&ctx.title, ctx.year, None);
                let ep = (ctx.progress.floor() as i32) + 1;
                self.modal = Some(ExtModal::Loading {
                    title: ctx.extension.name.clone(),
                    status: format!("Searching torrents for '{query}'…"),
                });
                std::thread::spawn(move || {
                    let use_smart = loaded
                        .torrent_get_settings()
                        .map(|s| s.can_smart_search)
                        .unwrap_or(false);
                    let result = if use_smart {
                        loaded.torrent_smart_search(&AnimeTorrentSmartSearchOptions {
                            media,
                            query,
                            batch: false,
                            episode_number: ep,
                            resolution: String::new(),
                            anidb_aid: 0,
                            anidb_eid: 0,
                            best_releases: false,
                        })
                    } else {
                        loaded.torrent_search(&AnimeTorrentSearchOptions { media, query })
                    };
                    let _ = tx.send(ExtWorkerResult::Torrents { ctx, result });
                });
            }
            _ => return Some(format!("Unsupported extension type: {ext_type}")),
        }
        None
    }

    fn spawn_find_episodes(&mut self, ctx: ActionContext, provider_media_id: String) {
        let tx = self.tx.clone();
        let loaded = ctx.loaded.clone();
        self.modal = Some(ExtModal::Loading {
            title: ctx.extension.name.clone(),
            status: "Fetching episode list…".into(),
        });
        std::thread::spawn(move || {
            let result = loaded.onlinestream_find_episodes(&provider_media_id);
            let _ = tx.send(ExtWorkerResult::Episodes { ctx, result });
        });
    }

    fn spawn_find_episode_server(
        &mut self,
        ctx: ActionContext,
        episode: EpisodeDetails,
        server: String,
    ) {
        let tx = self.tx.clone();
        let loaded = ctx.loaded.clone();
        self.modal = Some(ExtModal::Loading {
            title: ctx.extension.name.clone(),
            status: format!("Resolving Episode {} ({server})…", episode.number),
        });
        std::thread::spawn(move || {
            let result = loaded.onlinestream_find_episode_server(&episode, &server);
            let _ = tx.send(ExtWorkerResult::EpisodeServer {
                ctx,
                episode,
                result,
            });
        });
    }

    fn spawn_find_chapters(&mut self, ctx: ActionContext, provider_media_id: String) {
        let tx = self.tx.clone();
        let loaded = ctx.loaded.clone();
        self.modal = Some(ExtModal::Loading {
            title: ctx.extension.name.clone(),
            status: "Fetching chapter list…".into(),
        });
        std::thread::spawn(move || {
            let result = loaded.manga_find_chapters(&provider_media_id);
            let _ = tx.send(ExtWorkerResult::Chapters { ctx, result });
        });
    }

    fn open_or_download_chapter(
        &mut self,
        ctx: ActionContext,
        chapters: Vec<ChapterDetails>,
        chapter_idx: usize,
    ) {
        let Some(chapter) = chapters.get(chapter_idx) else {
            return;
        };
        if is_manga_chapter_cached(&ctx.extension.id, &chapter.id) {
            let dir = manga_chapter_dir(&ctx.extension.id, &chapter.id);
            let pages = collect_sorted_pages(&dir);
            if !pages.is_empty() {
                self.prefetched
                    .insert((ctx.extension.id.clone(), chapter.id.clone()));
                self.maybe_prefetch_next_chapter(&ctx, &chapters, chapter_idx);
                let mut reader = MangaReaderState::new(pages);
                if let Some(&(mode, scroll_y, page_idx)) =
                    self.chapter_positions.get(&(ctx.extension.id.clone(), chapter.id.clone()))
                {
                    reader.mode = mode;
                    reader.scroll_y = scroll_y;
                    reader.page_idx = page_idx.min(reader.pages.len().saturating_sub(1));
                }
                self.modal = Some(ExtModal::MangaReader {
                    ctx,
                    chapters,
                    chapter_idx,
                    chapter_dir: dir,
                    reader,
                });
                return;
            }
        }
        self.spawn_open_chapter(ctx, chapters, chapter_idx);
    }

    fn maybe_prefetch_next_chapter(
        &mut self,
        ctx: &ActionContext,
        chapters: &[ChapterDetails],
        chapter_idx: usize,
    ) {
        let Some(next_idx) = adjacent_chapter_index(chapters, chapter_idx, true) else {
            return;
        };
        let Some(next_ch) = chapters.get(next_idx) else {
            return;
        };
        let key = (ctx.extension.id.clone(), next_ch.id.clone());
        if self.prefetched.contains(&key)
            || self.prefetching.as_ref() == Some(&key)
            || is_manga_chapter_cached(&ctx.extension.id, &next_ch.id)
        {
            self.prefetched.insert(key);
            return;
        }
        self.prefetching = Some(key);
        let tx = self.tx.clone();
        let loaded = ctx.loaded.clone();
        let ext_id = ctx.extension.id.clone();
        let ch_id = next_ch.id.clone();
        let ch_label = next_ch.chapter.clone();
        std::thread::spawn(move || {
            let result = loaded
                .manga_find_chapter_pages(&ch_id)
                .and_then(|pages| download_manga_chapter_pages(&ext_id, &ch_id, &pages));
            let _ = tx.send(ExtWorkerResult::ChapterPrefetched {
                extension_id: ext_id,
                chapter_id: ch_id,
                chapter_label: ch_label,
                result,
            });
        });
    }

    fn spawn_open_chapter(
        &mut self,
        ctx: ActionContext,
        chapters: Vec<ChapterDetails>,
        chapter_idx: usize,
    ) {
        let Some(chapter) = chapters.get(chapter_idx).cloned() else {
            return;
        };
        let tx = self.tx.clone();
        let loaded = ctx.loaded.clone();
        let ext_id = ctx.extension.id.clone();
        let ch_id = chapter.id.clone();
        self.modal = Some(ExtModal::Loading {
            title: ctx.extension.name.clone(),
            status: format!("Downloading pages for Chapter {}…", chapter.chapter),
        });
        std::thread::spawn(move || {
            let result = loaded
                .manga_find_chapter_pages(&ch_id)
                .and_then(|pages| download_manga_chapter_pages(&ext_id, &ch_id, &pages));
            let _ = tx.send(ExtWorkerResult::ChapterOpened {
                ctx,
                chapters,
                chapter_idx,
                result,
            });
        });
    }

    fn spawn_get_magnet(&mut self, ctx: ActionContext, torrent: AnimeTorrent) {
        let tx = self.tx.clone();
        let loaded = ctx.loaded.clone();
        self.modal = Some(ExtModal::Loading {
            title: ctx.extension.name.clone(),
            status: format!("Resolving magnet for {}…", torrent.name),
        });
        std::thread::spawn(move || {
            let result = loaded.torrent_get_magnet_link(&torrent);
            let _ = tx.send(ExtWorkerResult::MagnetResolved { torrent, result });
        });
    }

    pub fn draw(&self, frame: &mut Frame<'_>, theme: &Theme) {
        let Some(modal) = &self.modal else {
            return;
        };

        let area = centered_rect(82, 22, frame.area());
        frame.render_widget(Clear, area);

        match modal {
            ExtModal::Manager {
                extensions,
                selected,
            } => {
                let items: Vec<ListItem> = if extensions.is_empty() {
                    vec![ListItem::new("No extensions installed yet. Press 'i' to install from manifest.json URL or path.")]
                } else {
                    extensions
                        .iter()
                        .map(|ext| {
                            let state = if ext.enabled { "enabled" } else { "disabled" };
                            ListItem::new(format!(
                                "{}  [{}]  v{}  ({})",
                                ext.name, ext.ext_type, ext.version, state
                            ))
                        })
                        .collect()
                };
                render_selectable_list(
                    frame,
                    area,
                    " Seanime Extensions (i install · Space toggle · c config · d remove · x clear cache · Esc close) ",
                    items,
                    *selected,
                    theme,
                );
            }
            ExtModal::InstallInput { input } => {
                let box_area = centered_rect(76, 7, frame.area());
                frame.render_widget(Clear, box_area);
                frame.render_widget(
                    Paragraph::new(vec![
                        Line::from("Enter manifest.json URL or local file path:").style(Style::default().fg(theme.muted)),
                        Line::from(input.as_str()).style(Style::default().fg(theme.text).add_modifier(Modifier::BOLD)),
                        Line::from("Enter: install    Esc: back").style(Style::default().fg(theme.accent_secondary)),
                    ])
                    .block(theme.block(" Install Seanime Extension ", true))
                    .wrap(Wrap { trim: true }),
                    box_area,
                );
            }
            ExtModal::PrefInput {
                extension_id,
                hint,
                input,
            } => {
                let box_area = centered_rect(76, 8, frame.area());
                frame.render_widget(Clear, box_area);
                frame.render_widget(
                    Paragraph::new(vec![
                        Line::from(format!("Extension: {extension_id} · Fields: {hint}")).style(Style::default().fg(theme.muted)),
                        Line::from("Enter key=value:").style(Style::default().fg(theme.muted)),
                        Line::from(input.as_str()).style(Style::default().fg(theme.text).add_modifier(Modifier::BOLD)),
                        Line::from("Enter: save    Esc: back").style(Style::default().fg(theme.accent_secondary)),
                    ])
                    .block(theme.block(" Extension Preference ", true))
                    .wrap(Wrap { trim: true }),
                    box_area,
                );
            }
            ExtModal::SelectExtension {
                title,
                extensions,
                selected,
                ..
            } => {
                let items = extensions
                    .iter()
                    .map(|ext| ListItem::new(format!("{}  [{}]", ext.name, ext.ext_type)))
                    .collect();
                render_selectable_list(
                    frame,
                    area,
                    &format!(" Select Provider for {title} (Enter open · s re-search · Esc close) "),
                    items,
                    *selected,
                    theme,
                );
            }
            ExtModal::Loading { title, status } => {
                let box_area = centered_rect(64, 6, frame.area());
                frame.render_widget(Clear, box_area);
                frame.render_widget(
                    Paragraph::new(vec![
                        Line::from(status.as_str()).style(Style::default().fg(theme.text)),
                        Line::from("Esc: cancel").style(Style::default().fg(theme.muted)),
                    ])
                    .block(theme.block(format!(" {title} "), true))
                    .wrap(Wrap { trim: true }),
                    box_area,
                );
            }
            ExtModal::StreamSearchResults {
                ctx,
                results,
                selected,
            } => {
                let items = results
                    .iter()
                    .map(|r| ListItem::new(format!("{}  [{}]", r.title, r.sub_or_dub)))
                    .collect();
                render_selectable_list(
                    frame,
                    area,
                    &format!(" {} — Pick Match (Enter select · f refine · Esc close) ", ctx.extension.name),
                    items,
                    *selected,
                    theme,
                );
            }
            ExtModal::EpisodeList {
                ctx,
                episodes,
                selected,
            } => {
                let items = episodes
                    .iter()
                    .map(|ep| {
                        let title = if ep.title.is_empty() {
                            String::new()
                        } else {
                            format!(" — {}", ep.title)
                        };
                        ListItem::new(format!("Episode {}{}", ep.number, title))
                    })
                    .collect();
                render_selectable_list(
                    frame,
                    area,
                    &format!(" {} — Episodes (Enter play · s re-search · Esc close) ", ctx.title),
                    items,
                    *selected,
                    theme,
                );
            }
            ExtModal::ServerOrSourcePicker {
                episode,
                servers,
                server_result,
                selected,
                ..
            } => {
                let (title, items): (String, Vec<ListItem>) = if let Some(sr) = server_result {
                    (
                        format!(" Episode {} — Pick Video Source ({}) ", episode.number, sr.server),
                        sr.video_sources
                            .iter()
                            .map(|src| {
                                ListItem::new(format!(
                                    "{} [{}] {}",
                                    if src.quality.is_empty() { "default" } else { &src.quality },
                                    src.r#type,
                                    src.label
                                ))
                            })
                            .collect(),
                    )
                } else {
                    (
                        format!(" Episode {} — Pick Server ", episode.number),
                        servers.iter().map(|s| ListItem::new(s.as_str())).collect(),
                    )
                };
                render_selectable_list(frame, area, &title, items, *selected, theme);
            }
            ExtModal::MangaSearchResults {
                ctx,
                results,
                selected,
            } => {
                let items = results
                    .iter()
                    .map(|r| {
                        let yr = if r.year > 0 { format!(" ({})", r.year) } else { String::new() };
                        ListItem::new(format!("{}{}", r.title, yr))
                    })
                    .collect();
                render_selectable_list(
                    frame,
                    area,
                    &format!(" {} — Pick Manga (Enter select · f refine · Esc close) ", ctx.extension.name),
                    items,
                    *selected,
                    theme,
                );
            }
            ExtModal::ChapterList {
                ctx,
                chapters,
                selected,
            } => {
                let items = chapters
                    .iter()
                    .map(|ch| {
                        let lang = if ch.language.is_empty() {
                            String::new()
                        } else {
                            format!(" [{}]", ch.language)
                        };
                        let cached = if is_manga_chapter_cached(&ctx.extension.id, &ch.id) {
                            " [cached]"
                        } else {
                            ""
                        };
                        ListItem::new(format!("Ch. {} — {}{}{}", ch.chapter, ch.title, lang, cached))
                    })
                    .collect();
                render_selectable_list(
                    frame,
                    area,
                    &format!(" {} — Chapters (Enter read · d del cache · D clear all · s re-search · Esc close) ", ctx.title),
                    items,
                    *selected,
                    theme,
                );
            }
            ExtModal::MangaReader {
                ctx,
                chapters,
                chapter_idx,
                reader,
                ..
            } => {
                let full = frame.area();
                frame.render_widget(Clear, full);
                let ch_label = chapters
                    .get(*chapter_idx)
                    .map(|c| c.chapter.as_str())
                    .unwrap_or("?");
                let (cols, rows, px_w, px_h) = crossterm::terminal::window_size()
                    .map(|d| (d.columns, d.rows, d.width, d.height))
                    .unwrap_or((full.width, full.height, 0, 0));
                let reader_area = reader.strip_viewport_rect(full, cols, rows, px_w, px_h);
                let eff_pct = reader.effective_width_pct(full, cols, rows, px_w, px_h);
                let next_status = adjacent_chapter_index(chapters, *chapter_idx, true)
                    .and_then(|idx| chapters.get(idx))
                    .map(|next_ch| {
                        let key = (ctx.extension.id.clone(), next_ch.id.clone());
                        if self.prefetched.contains(&key) || is_manga_chapter_cached(&key.0, &key.1) {
                            " · next ready"
                        } else if self.prefetching.as_ref() == Some(&key) {
                            " · downloading next…"
                        } else {
                            ""
                        }
                    })
                    .unwrap_or("");
                let title = match reader.mode {
                    ReaderMode::Strip => format!(
                        " {} · Ch. {} · {}% ({}/{}) [Scroll {}%]{} ",
                        ctx.title,
                        ch_label,
                        reader.scroll_percent(),
                        reader.current_segment_index() + 1,
                        reader.pages.len(),
                        eff_pct,
                        next_status
                    ),
                    ReaderMode::Page => format!(
                        " {} · Ch. {} · Page {}/{} [Page]{} ",
                        ctx.title,
                        ch_label,
                        reader.page_idx + 1,
                        reader.pages.len(),
                        next_status
                    ),
                };
                frame.render_widget(theme.block(title, true), reader_area);
                if full.height > 1 {
                    let bar = Rect {
                        x: full.x,
                        y: full.y + full.height - 1,
                        width: full.width,
                        height: 1,
                    };
                    frame.render_widget(
                        Paragraph::new("j/k scroll · Space/Bksp page · +/- width · m mode · g/G top/end · [/] ch · c list · q exit")
                            .style(Style::default().fg(theme.muted)),
                        bar,
                    );
                }
            }
            ExtModal::TorrentResults {
                ctx,
                torrents,
                selected,
            } => {
                let items = torrents
                    .iter()
                    .map(|t| {
                        let size = if !t.formatted_size.is_empty() {
                            t.formatted_size.clone()
                        } else if t.size > 0 {
                            format!("{:.1} MB", t.size as f64 / (1024.0 * 1024.0))
                        } else {
                            "?".into()
                        };
                        ListItem::new(format!(
                            "{}  [{} · S:{} L:{}]",
                            t.name, size, t.seeders, t.leechers
                        ))
                    })
                    .collect();
                render_selectable_list(
                    frame,
                    area,
                    &format!(" {} — Torrents (Enter open magnet · f refine · Esc close) ", ctx.title),
                    items,
                    *selected,
                    theme,
                );
            }
            ExtModal::CustomSearchQuery { ctx, input } => {
                let box_area = centered_rect(72, 7, frame.area());
                frame.render_widget(Clear, box_area);
                frame.render_widget(
                    Paragraph::new(vec![
                        Line::from(format!("Search query in {}:", ctx.extension.name)).style(Style::default().fg(theme.muted)),
                        Line::from(input.as_str()).style(Style::default().fg(theme.text).add_modifier(Modifier::BOLD)),
                        Line::from("Enter: search    Esc: cancel").style(Style::default().fg(theme.accent_secondary)),
                    ])
                    .block(theme.block(" Provider Search ", true))
                    .wrap(Wrap { trim: true }),
                    box_area,
                );
            }
            ExtModal::ConfirmProgress {
                title, label, ..
            } => {
                let box_area = centered_rect(64, 6, frame.area());
                frame.render_widget(Clear, box_area);
                frame.render_widget(
                    Paragraph::new(vec![
                        Line::from(format!("Update progress for {title} to {label}?")).style(Style::default().fg(theme.text)),
                        Line::from("y / Enter: yes    n / Esc: no").style(Style::default().fg(theme.accent_secondary)),
                    ])
                    .block(theme.block(" Sync Progress ", true))
                    .wrap(Wrap { trim: true }),
                    box_area,
                );
            }
        }
    }
}

fn render_selectable_list(
    frame: &mut Frame<'_>,
    area: Rect,
    title: &str,
    items: Vec<ListItem<'_>>,
    selected: usize,
    theme: &Theme,
) {
    let mut state = ListState::default();
    if !items.is_empty() {
        state.select(Some(selected.min(items.len().saturating_sub(1))));
    }
    let list = List::new(items)
        .style(Style::default().fg(theme.text))
        .block(theme.block(title, true))
        .highlight_style(theme.highlight_style());
    frame.render_stateful_widget(list, area, &mut state);
}

fn centered_rect(width: u16, height: u16, area: Rect) -> Rect {
    let w = width.min(area.width.saturating_sub(2)).max(20);
    let h = height.min(area.height.saturating_sub(2)).max(5);
    Rect {
        x: area.x + area.width.saturating_sub(w) / 2,
        y: area.y + area.height.saturating_sub(h) / 2,
        width: w,
        height: h,
    }
}

fn collect_sorted_pages(dir: &PathBuf) -> Vec<PathBuf> {
    let mut files: Vec<PathBuf> = std::fs::read_dir(dir)
        .ok()
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| !e.file_name().to_string_lossy().starts_with('.'))
        .map(|e| e.path())
        .filter(|p| p.is_file())
        .collect();
    files.sort();
    files
}

fn adjacent_chapter_index(
    chapters: &[ChapterDetails],
    current: usize,
    next: bool,
) -> Option<usize> {
    if chapters.len() <= 1 {
        return None;
    }
    let first_num = chapters.first().and_then(|c| c.chapter.parse::<f64>().ok());
    let last_num = chapters.last().and_then(|c| c.chapter.parse::<f64>().ok());
    let descending = match (first_num, last_num) {
        (Some(a), Some(b)) => a > b,
        _ => false,
    };
    let forward_in_vec = if descending { !next } else { next };
    if forward_in_vec {
        (current + 1 < chapters.len()).then_some(current + 1)
    } else {
        current.checked_sub(1)
    }
}

fn open_manga_dir(dir: &PathBuf) -> String {
    let first_image = std::fs::read_dir(dir)
        .ok()
        .and_then(|entries| {
            let mut files: Vec<PathBuf> = entries
                .flatten()
                .map(|e| e.path())
                .filter(|p| p.is_file())
                .collect();
            files.sort();
            files.into_iter().next()
        })
        .unwrap_or_else(|| dir.clone());

    for viewer in ["imv", "feh", "nsxiv", "sxiv"] {
        if Command::new(viewer)
            .arg(dir)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .is_ok()
        {
            return format!("Opened chapter in {viewer}: {}", dir.display());
        }
    }

    if open_with_xdg(&first_image.to_string_lossy()) {
        format!("Opened chapter via xdg-open: {}", dir.display())
    } else {
        format!("Chapter pages saved to {}", dir.display())
    }
}

pub(crate) fn open_with_xdg(target: &str) -> bool {
    Command::new("xdg-open")
        .arg(target)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .is_ok()
}

pub(crate) fn copy_to_clipboard(text: &str) -> bool {
    for (bin, args) in [
        ("wl-copy", &[][..]),
        ("xclip", &["-selection", "clipboard"][..]),
        ("xsel", &["--clipboard", "--input"][..]),
    ] {
        if let Ok(mut child) = Command::new(bin)
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
        {
            if let Some(mut stdin) = child.stdin.take() {
                use std::io::Write;
                let _ = stdin.write_all(text.as_bytes());
            }
            if child.wait().is_ok_and(|s| s.success()) {
                return true;
            }
        }
    }
    false
}
