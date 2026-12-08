pub mod host_api;
pub mod manifest;
pub mod runtime;
pub mod types;

use std::{
    collections::HashMap,
    fs,
    path::{Path, PathBuf},
    time::Duration,
};

use serde::Serialize;

use crate::database::{Database, InstalledExtension};

pub use types::*;

#[derive(Debug, Clone)]
pub struct LoadedExtension {
    pub manifest: ExtensionManifest,
    pub payload: String,
    pub preferences: HashMap<String, String>,
}

impl LoadedExtension {
    pub fn ext_type(&self) -> Result<ExtensionType, String> {
        ExtensionType::parse(&self.manifest.r#type)
    }

    fn call<T: serde::de::DeserializeOwned>(
        &self,
        method: &str,
        args_json: Vec<String>,
    ) -> Result<(T, Vec<String>), String> {
        runtime::call_provider_method(
            self.manifest.language,
            &self.payload,
            self.preferences.clone(),
            method,
            args_json,
        )
    }

    // =========================================================================
    // onlinestream-provider

    pub fn onlinestream_get_settings(&self) -> Result<OnlineStreamSettings, String> {
        self.ensure_type(ExtensionType::OnlinestreamProvider)?;
        let (settings, _) = self.call("getSettings", vec![])?;
        Ok(settings)
    }

    pub fn onlinestream_search(
        &self,
        opts: &OnlineStreamSearchOptions,
    ) -> Result<Vec<OnlineStreamSearchResult>, String> {
        self.ensure_type(ExtensionType::OnlinestreamProvider)?;
        let arg = to_json(opts)?;
        let (results, _) = self.call::<Option<Vec<OnlineStreamSearchResult>>>("search", vec![arg])?;
        Ok(results.unwrap_or_default())
    }

    pub fn onlinestream_find_episodes(&self, id: &str) -> Result<Vec<EpisodeDetails>, String> {
        self.ensure_type(ExtensionType::OnlinestreamProvider)?;
        let arg = to_json(&id)?;
        let (mut episodes, _) =
            self.call::<Option<Vec<EpisodeDetails>>>("findEpisodes", vec![arg])?;
        let episodes = episodes.take().unwrap_or_default();
        Ok(episodes
            .into_iter()
            .map(|mut ep| {
                if ep.provider.is_empty() {
                    ep.provider = self.manifest.id.clone();
                }
                ep
            })
            .collect())
    }

    pub fn onlinestream_find_episode_server(
        &self,
        episode: &EpisodeDetails,
        server: &str,
    ) -> Result<EpisodeServer, String> {
        self.ensure_type(ExtensionType::OnlinestreamProvider)?;
        let ep_arg = to_json(episode)?;
        let srv_arg = to_json(&server)?;
        let (mut server_res, _) =
            self.call::<EpisodeServer>("findEpisodeServer", vec![ep_arg, srv_arg])?;
        if server_res.provider.is_empty() {
            server_res.provider = self.manifest.id.clone();
        }
        Ok(server_res)
    }

    // =========================================================================
    // manga-provider

    pub fn manga_get_settings(&self) -> Result<MangaSettings, String> {
        self.ensure_type(ExtensionType::MangaProvider)?;
        let (settings, _) = self.call("getSettings", vec![])?;
        Ok(settings)
    }

    pub fn manga_search(&self, opts: &MangaSearchOptions) -> Result<Vec<MangaSearchResult>, String> {
        self.ensure_type(ExtensionType::MangaProvider)?;
        let arg = to_json(opts)?;
        let (results, _) = self.call::<Option<Vec<MangaSearchResult>>>("search", vec![arg])?;
        Ok(results
            .unwrap_or_default()
            .into_iter()
            .map(|mut item| {
                if item.provider.is_empty() {
                    item.provider = self.manifest.id.clone();
                }
                item
            })
            .collect())
    }

    pub fn manga_find_chapters(&self, id: &str) -> Result<Vec<ChapterDetails>, String> {
        self.ensure_type(ExtensionType::MangaProvider)?;
        let arg = to_json(&id)?;
        let (chapters, _) = self.call::<Option<Vec<ChapterDetails>>>("findChapters", vec![arg])?;
        Ok(chapters
            .unwrap_or_default()
            .into_iter()
            .map(|mut ch| {
                if ch.provider.is_empty() {
                    ch.provider = self.manifest.id.clone();
                }
                ch
            })
            .collect())
    }

    pub fn manga_find_chapter_pages(&self, id: &str) -> Result<Vec<ChapterPage>, String> {
        self.ensure_type(ExtensionType::MangaProvider)?;
        let arg = to_json(&id)?;
        let (pages, _) = self.call::<Option<Vec<ChapterPage>>>("findChapterPages", vec![arg])?;
        Ok(pages
            .unwrap_or_default()
            .into_iter()
            .map(|mut page| {
                if page.provider.is_empty() {
                    page.provider = self.manifest.id.clone();
                }
                page
            })
            .collect())
    }

    // =========================================================================
    // anime-torrent-provider

    pub fn torrent_get_settings(&self) -> Result<AnimeTorrentProviderSettings, String> {
        self.ensure_type(ExtensionType::AnimeTorrentProvider)?;
        let (settings, _) = self.call("getSettings", vec![])?;
        Ok(settings)
    }

    pub fn torrent_search(
        &self,
        opts: &AnimeTorrentSearchOptions,
    ) -> Result<Vec<AnimeTorrent>, String> {
        self.ensure_type(ExtensionType::AnimeTorrentProvider)?;
        let arg = to_json(opts)?;
        let (torrents, _) = self.call::<Option<Vec<AnimeTorrent>>>("search", vec![arg])?;
        Ok(torrents
            .unwrap_or_default()
            .into_iter()
            .map(|mut t| {
                if t.provider.is_empty() {
                    t.provider = self.manifest.id.clone();
                }
                t
            })
            .collect())
    }

    pub fn torrent_smart_search(
        &self,
        opts: &AnimeTorrentSmartSearchOptions,
    ) -> Result<Vec<AnimeTorrent>, String> {
        self.ensure_type(ExtensionType::AnimeTorrentProvider)?;
        let arg = to_json(opts)?;
        let (torrents, _) = self.call::<Option<Vec<AnimeTorrent>>>("smartSearch", vec![arg])?;
        Ok(torrents
            .unwrap_or_default()
            .into_iter()
            .map(|mut t| {
                if t.provider.is_empty() {
                    t.provider = self.manifest.id.clone();
                }
                t
            })
            .collect())
    }

    pub fn torrent_get_magnet_link(&self, torrent: &AnimeTorrent) -> Result<String, String> {
        self.ensure_type(ExtensionType::AnimeTorrentProvider)?;
        if !torrent.magnet_link.trim().is_empty() {
            return Ok(torrent.magnet_link.clone());
        }
        let arg = to_json(torrent)?;
        let (magnet, _) = self.call::<Option<String>>("getTorrentMagnetLink", vec![arg])?;
        magnet
            .filter(|m| !m.trim().is_empty())
            .ok_or_else(|| "Provider returned an empty magnet link".to_owned())
    }

    fn ensure_type(&self, expected: ExtensionType) -> Result<(), String> {
        let actual = self.ext_type()?;
        if actual != expected {
            return Err(format!(
                "Extension '{}' is a '{}', expected '{}'",
                self.manifest.id,
                actual.as_str(),
                expected.as_str()
            ));
        }
        Ok(())
    }
}

fn to_json<T: Serialize>(value: &T) -> Result<String, String> {
    serde_json::to_string(value).map_err(|e| format!("Failed to serialize argument: {e}"))
}

// =============================================================================
// High-level install / load / cache operations

pub fn install_extension(
    db: &Database,
    base_dir: &Path,
    manifest_source: &str,
) -> Result<InstalledExtension, String> {
    let (manifest, payload, manifest_json) = manifest::load_manifest_and_payload(manifest_source)?;
    manifest::save_extension_files(base_dir, &manifest, &manifest_json, &payload)?;

    let row = InstalledExtension {
        id: manifest.id.clone(),
        name: manifest.name.clone(),
        ext_type: manifest.r#type.clone(),
        version: manifest.version.clone(),
        lang: manifest.lang.clone(),
        language: manifest.language.as_str().to_owned(),
        manifest_uri: manifest.manifest_uri.clone(),
        enabled: true,
        manifest_json,
    };
    db.upsert_extension(&row)
        .map_err(|e| format!("Failed to save extension in database: {e}"))?;
    Ok(row)
}

pub fn uninstall_extension(db: &Database, base_dir: &Path, id: &str) -> Result<bool, String> {
    manifest::remove_extension_files(base_dir, id)?;
    db.delete_extension(id)
        .map_err(|e| format!("Failed to remove extension from database: {e}"))
}

pub fn load_extension(
    db: &Database,
    base_dir: &Path,
    row: &InstalledExtension,
) -> Result<LoadedExtension, String> {
    let manifest: ExtensionManifest = serde_json::from_str(&row.manifest_json)
        .map_err(|e| format!("Corrupt manifest for '{}': {e}", row.id))?;
    let raw_payload = manifest::read_payload_for_manifest(base_dir, &manifest)?;
    let saved_vec = db
        .get_extension_preferences(&row.id)
        .map_err(|e| format!("Failed to load preferences for '{}': {e}", row.id))?;
    let saved_map: HashMap<String, String> = saved_vec.into_iter().collect();
    let (preferences, payload) =
        manifest::resolve_preferences_and_payload(&manifest, &raw_payload, &saved_map);

    Ok(LoadedExtension {
        manifest,
        payload,
        preferences,
    })
}

pub fn build_extension_media(title: &str, release_year: Option<i32>, anilist_id: Option<i64>) -> ExtensionMedia {
    ExtensionMedia {
        id: anilist_id.unwrap_or(0),
        english_title: Some(title.to_owned()),
        romaji_title: title.to_owned(),
        episode_count: -1,
        start_date: release_year.map(|year| FuzzyDate {
            year,
            month: None,
            day: None,
        }),
        ..Default::default()
    }
}

pub fn manga_cache_root() -> PathBuf {
    if let Some(dir) = std::env::var_os("NITROTRACK_MANGA_CACHE_DIR").filter(|v| !v.is_empty()) {
        return PathBuf::from(dir);
    }
    let cache_root = std::env::var_os("XDG_CACHE_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var_os("HOME")
                .filter(|v| !v.is_empty())
                .map(|home| PathBuf::from(home).join(".cache"))
        })
        .unwrap_or_else(std::env::temp_dir);
    cache_root.join("nitrotrack").join("manga")
}

pub fn manga_chapter_dir_in(root: &Path, extension_id: &str, chapter_id: &str) -> PathBuf {
    let safe_ext: String = extension_id
        .chars()
        .map(|ch| if ch.is_ascii_alphanumeric() || ch == '-' || ch == '_' || ch == '.' { ch } else { '_' })
        .collect();
    let safe_chapter: String = chapter_id
        .chars()
        .map(|ch| if ch.is_ascii_alphanumeric() || ch == '-' || ch == '_' { ch } else { '_' })
        .collect();
    root.join(safe_ext).join(safe_chapter)
}

pub fn manga_chapter_dir(extension_id: &str, chapter_id: &str) -> PathBuf {
    manga_chapter_dir_in(&manga_cache_root(), extension_id, chapter_id)
}

pub fn is_manga_chapter_cached_in(root: &Path, extension_id: &str, chapter_id: &str) -> bool {
    let dir = manga_chapter_dir_in(root, extension_id, chapter_id);
    if dir.join(".complete").is_file() {
        return true;
    }
    // Also recognize chapters cached before `.complete` markers were introduced.
    fs::read_dir(&dir)
        .ok()
        .into_iter()
        .flatten()
        .flatten()
        .any(|entry| {
            entry.path().is_file()
                && !entry
                    .file_name()
                    .to_string_lossy()
                    .starts_with('.')
        })
}

pub fn is_manga_chapter_cached(extension_id: &str, chapter_id: &str) -> bool {
    is_manga_chapter_cached_in(&manga_cache_root(), extension_id, chapter_id)
}

pub fn delete_manga_chapter_cache_in(
    root: &Path,
    extension_id: &str,
    chapter_id: &str,
) -> Result<bool, String> {
    let dir = manga_chapter_dir_in(root, extension_id, chapter_id);
    if !dir.exists() {
        return Ok(false);
    }
    fs::remove_dir_all(&dir)
        .map_err(|e| format!("Failed to delete cached chapter {}: {e}", dir.display()))?;
    Ok(true)
}

pub fn delete_manga_chapter_cache(extension_id: &str, chapter_id: &str) -> Result<bool, String> {
    delete_manga_chapter_cache_in(&manga_cache_root(), extension_id, chapter_id)
}

pub fn delete_extension_manga_cache_in(root: &Path, extension_id: &str) -> Result<usize, String> {
    let safe_ext: String = extension_id
        .chars()
        .map(|ch| if ch.is_ascii_alphanumeric() || ch == '-' || ch == '_' || ch == '.' { ch } else { '_' })
        .collect();
    let ext_dir = root.join(safe_ext);
    if !ext_dir.exists() {
        return Ok(0);
    }
    let count = fs::read_dir(&ext_dir)
        .map_err(|e| format!("Failed to read {}: {e}", ext_dir.display()))?
        .flatten()
        .filter(|e| e.path().is_dir())
        .count();
    fs::remove_dir_all(&ext_dir)
        .map_err(|e| format!("Failed to clear {}: {e}", ext_dir.display()))?;
    Ok(count)
}

pub fn delete_extension_manga_cache(extension_id: &str) -> Result<usize, String> {
    delete_extension_manga_cache_in(&manga_cache_root(), extension_id)
}

pub fn clear_all_manga_cache_in(root: &Path) -> Result<usize, String> {
    if !root.exists() {
        return Ok(0);
    }
    let mut count = 0usize;
    for ext_entry in fs::read_dir(root)
        .map_err(|e| format!("Failed to read {}: {e}", root.display()))?
        .flatten()
    {
        if ext_entry.path().is_dir() {
            count += fs::read_dir(ext_entry.path())
                .ok()
                .into_iter()
                .flatten()
                .flatten()
                .filter(|e| e.path().is_dir())
                .count();
        }
    }
    fs::remove_dir_all(root)
        .map_err(|e| format!("Failed to clear {}: {e}", root.display()))?;
    Ok(count)
}

pub fn clear_all_manga_cache() -> Result<usize, String> {
    clear_all_manga_cache_in(&manga_cache_root())
}

/// Download manga chapter pages into the XDG cache directory so an image viewer can open them.
pub fn download_manga_chapter_pages(
    extension_id: &str,
    chapter_id: &str,
    pages: &[ChapterPage],
) -> Result<PathBuf, String> {
    if pages.is_empty() {
        return Err("Chapter returned 0 pages".into());
    }

    let dir = manga_chapter_dir(extension_id, chapter_id);
    fs::create_dir_all(&dir)
        .map_err(|e| format!("Failed to create chapter cache directory: {e}"))?;

    let agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(35)))
        .build()
        .new_agent();

    let mut ordered: Vec<&ChapterPage> = pages.iter().collect();
    ordered.sort_by_key(|p| p.index);

    for (pos, page) in ordered.iter().enumerate() {
        let ext = page
            .url
            .split(['?', '#'])
            .next()
            .and_then(|u| u.rsplit('/').next())
            .and_then(|name| name.rsplit_once('.').map(|(_, ext)| ext))
            .filter(|ext| !ext.is_empty() && ext.len() <= 5 && ext.chars().all(|c| c.is_ascii_alphanumeric()))
            .unwrap_or("jpg");
        let file_path = dir.join(format!("{:04}.{ext}", pos + 1));
        if file_path.is_file() {
            continue;
        }
        let mut req = agent.get(&page.url).header(
            "User-Agent",
            "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/126.0.0.0 Safari/537.36",
        );
        for (k, v) in &page.headers {
            req = req.header(k.as_str(), v.as_str());
        }
        let mut resp = req
            .call()
            .map_err(|e| format!("Failed to download page {}: {e}", pos + 1))?;
        let bytes = resp
            .body_mut()
            .read_to_vec()
            .map_err(|e| format!("Failed to read page {} bytes: {e}", pos + 1))?;
        fs::write(&file_path, bytes)
            .map_err(|e| format!("Failed to write {}: {e}", file_path.display()))?;
    }

    let _ = fs::write(dir.join(".complete"), b"ok");
    Ok(dir)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_test_dir(name: &str) -> PathBuf {
        std::env::temp_dir().join(format!(
            "nitrotrack-ext-{name}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ))
    }

    #[test]
    fn reject_unsupported_extension_type() {
        let dir = temp_test_dir("unsupported");
        fs::create_dir_all(&dir).unwrap();
        let manifest_path = dir.join("manifest.json");
        fs::write(
            &manifest_path,
            r#"{"id":"my-plugin","name":"My Plugin","version":"1.0.0","type":"plugin","language":"javascript","payload":"class Provider {}"}"#,
        )
        .unwrap();

        let err = manifest::load_manifest_and_payload(manifest_path.to_str().unwrap()).unwrap_err();
        assert!(err.contains("Unsupported Seanime extension type"));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn typescript_onlinestream_provider_runs_all_methods() {
        let code = r#"
            /// <reference path="./onlinestream-provider.d.ts" />
            interface Item { id: string; title: string; }
            class Provider {
                private baseUrl: string = "{{baseUrl}}";
                getSettings() {
                    return { episodeServers: ["vidcloud", "megacloud"], supportsDub: true };
                }
                async search(opts: { query: string; dub: boolean; year: number }) {
                    const pref = $getUserPreference("quality");
                    return [{ id: "show-1", title: `${opts.query} (${pref})`, url: this.baseUrl, subOrDub: opts.dub ? "dub" : "sub" }];
                }
                async findEpisodes(id: string) {
                    return [{ id: `${id}-ep-1`, number: 1, url: `${this.baseUrl}/1`, title: "Episode 1" }];
                }
                async findEpisodeServer(ep: { id: string }, server: string) {
                    return {
                        server,
                        headers: { Referer: this.baseUrl },
                        videoSources: [{
                            url: `${this.baseUrl}/stream.m3u8`,
                            type: "m3u8",
                            quality: "1080p",
                            subtitles: [{ id: "en", url: `${this.baseUrl}/en.vtt`, language: "en", isDefault: true }]
                        }]
                    };
                }
            }
        "#;

        let dir = temp_test_dir("onlinestream");
        fs::create_dir_all(&dir).unwrap();
        let db = Database::init_at(dir.join("test.db"));
        let manifest_path = dir.join("manifest.json");
        let manifest_json = serde_json::json!({
            "id": "ts-stream",
            "name": "TS Stream",
            "version": "1.0.0",
            "type": "onlinestream-provider",
            "language": "typescript",
            "userConfig": {
                "requiresConfig": false,
                "version": 1,
                "fields": [
                    { "type": "text", "name": "baseUrl", "label": "Base URL", "default": "https://example.invalid" },
                    { "type": "text", "name": "quality", "label": "Quality", "default": "1080p" }
                ]
            },
            "payload": code
        });
        fs::write(&manifest_path, manifest_json.to_string()).unwrap();

        let ext_dir = dir.join("extensions");
        let row = install_extension(&db, &ext_dir, manifest_path.to_str().unwrap()).unwrap();
        db.set_extension_preference(&row.id, "quality", "720p").unwrap();
        let loaded = load_extension(&db, &ext_dir, &row).unwrap();

        let settings = loaded.onlinestream_get_settings().unwrap();
        assert_eq!(settings.episode_servers, vec!["vidcloud", "megacloud"]);
        assert!(settings.supports_dub);

        let results = loaded
            .onlinestream_search(&OnlineStreamSearchOptions {
                media: build_extension_media("Frieren", Some(2023), Some(154587)),
                query: "Frieren".into(),
                dub: false,
                year: 2023,
            })
            .unwrap();
        assert_eq!(results.len(), 1);
        assert_eq!(results[0].title, "Frieren (720p)");
        assert_eq!(results[0].url, "https://example.invalid");

        let episodes = loaded.onlinestream_find_episodes(&results[0].id).unwrap();
        assert_eq!(episodes.len(), 1);
        assert_eq!(episodes[0].provider, "ts-stream");

        let server = loaded
            .onlinestream_find_episode_server(&episodes[0], "vidcloud")
            .unwrap();
        assert_eq!(server.server, "vidcloud");
        assert_eq!(server.headers.get("Referer").unwrap(), "https://example.invalid");
        assert_eq!(server.video_sources[0].url, "https://example.invalid/stream.m3u8");
        assert_eq!(server.video_sources[0].subtitles[0].language, "en");

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn manga_provider_uses_load_doc_and_cryptojs() {
        let code = r#"
            class Provider {
                getSettings() {
                    return { supportsMultiLanguage: true, supportsMultiScanlator: false };
                }
                search(opts) {
                    const $ = LoadDoc("<div class='item'><a href='/m/1' data-year='2020'>Berserk</a></div>");
                    return $(".item a").map((i, el) => ({
                        id: el.attr("href"),
                        title: el.text(),
                        year: Number(el.data("year"))
                    }));
                }
                findChapters(id) {
                    const hash = CryptoJS.MD5(id).toString();
                    return [{ id: hash, url: "https://example.invalid/c1", title: "Chapter 1", chapter: "1", index: 0, language: "en" }];
                }
                findChapterPages(id) {
                    return [{ url: `https://example.invalid/${id}/1.jpg`, index: 0, headers: { Referer: "https://example.invalid" } }];
                }
            }
        "#;

        let loaded = LoadedExtension {
            manifest: ExtensionManifest {
                id: "mock-manga".into(),
                name: "Mock Manga".into(),
                version: "1.0.0".into(),
                manifest_uri: String::new(),
                language: ExtensionLanguage::Javascript,
                r#type: "manga-provider".into(),
                description: String::new(),
                author: String::new(),
                icon: String::new(),
                website: String::new(),
                readme: String::new(),
                notes: String::new(),
                lang: "en".into(),
                user_config: None,
                payload: String::new(),
                payload_uri: String::new(),
                is_development: false,
            },
            payload: code.into(),
            preferences: HashMap::new(),
        };

        let settings = loaded.manga_get_settings().unwrap();
        assert!(settings.supports_multi_language);
        let search = loaded
            .manga_search(&MangaSearchOptions {
                query: "Berserk".into(),
                year: 0,
            })
            .unwrap();
        assert_eq!(search[0].id, "/m/1");
        assert_eq!(search[0].title, "Berserk");
        assert_eq!(search[0].year, 2020);

        let chapters = loaded.manga_find_chapters(&search[0].id).unwrap();
        assert_eq!(chapters[0].chapter, "1");
        assert!(!chapters[0].id.is_empty());

        let pages = loaded.manga_find_chapter_pages(&chapters[0].id).unwrap();
        assert_eq!(pages[0].headers.get("Referer").unwrap(), "https://example.invalid");
    }

    #[test]
    fn anime_torrent_provider_smart_search_and_magnet() {
        let code = r#"
            class Provider {
                getSettings() {
                    return { canSmartSearch: true, smartSearchFilters: ["episodeNumber", "resolution"], supportsAdult: false, type: "main" };
                }
                search(opts) {
                    return [{ name: opts.query + " 1080p", date: "2026-01-01T00:00:00Z", size: 1024, formattedSize: "1 KB", seeders: 12, leechers: 1, downloadCount: 5, link: "https://example.invalid/t/1", downloadUrl: "", resolution: "1080p", episodeNumber: 1, isBestRelease: false, confirmed: true }];
                }
                smartSearch(opts) {
                    return [{ name: `${opts.media.romajiTitle} - ${opts.episodeNumber} [${opts.resolution}p]`, date: "2026-01-01T00:00:00Z", size: 2048, formattedSize: "2 KB", seeders: 40, leechers: 2, downloadCount: 10, link: "https://example.invalid/t/2", downloadUrl: "", resolution: opts.resolution + "p", episodeNumber: opts.episodeNumber, isBestRelease: true, confirmed: true }];
                }
                getTorrentMagnetLink(t) {
                    return "magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef01234567&dn=" + encodeURIComponent(t.name);
                }
            }
        "#;

        let loaded = LoadedExtension {
            manifest: ExtensionManifest {
                id: "mock-torrent".into(),
                name: "Mock Torrent".into(),
                version: "1.0.0".into(),
                manifest_uri: String::new(),
                language: ExtensionLanguage::Javascript,
                r#type: "anime-torrent-provider".into(),
                description: String::new(),
                author: String::new(),
                icon: String::new(),
                website: String::new(),
                readme: String::new(),
                notes: String::new(),
                lang: "en".into(),
                user_config: None,
                payload: String::new(),
                payload_uri: String::new(),
                is_development: false,
            },
            payload: code.into(),
            preferences: HashMap::new(),
        };

        let settings = loaded.torrent_get_settings().unwrap();
        assert!(settings.can_smart_search);

        let torrents = loaded
            .torrent_smart_search(&AnimeTorrentSmartSearchOptions {
                media: build_extension_media("Dandadan", Some(2024), None),
                query: String::new(),
                batch: false,
                episode_number: 3,
                resolution: "1080".into(),
                anidb_aid: 0,
                anidb_eid: 0,
                best_releases: false,
            })
            .unwrap();
        assert_eq!(torrents.len(), 1);
        assert_eq!(torrents[0].episode_number, 3);

        let magnet = loaded.torrent_get_magnet_link(&torrents[0]).unwrap();
        assert!(magnet.starts_with("magnet:?xt=urn:btih:"));
    }

    #[test]
    fn manga_cache_detects_and_deletes_chapters() {
        let dir = temp_test_dir("manga-cache");
        let ch1 = manga_chapter_dir_in(&dir, "ext-a", "ch/1");
        let ch2 = manga_chapter_dir_in(&dir, "ext-a", "ch/2");
        let ch3 = manga_chapter_dir_in(&dir, "ext-b", "ch/3");
        fs::create_dir_all(&ch1).unwrap();
        fs::create_dir_all(&ch2).unwrap();
        fs::create_dir_all(&ch3).unwrap();
        fs::write(ch1.join("0001.jpg"), b"img").unwrap();
        fs::write(ch1.join(".complete"), b"ok").unwrap();
        fs::write(ch2.join("0001.jpg"), b"img").unwrap();
        fs::write(ch2.join(".complete"), b"ok").unwrap();
        fs::write(ch3.join("0001.jpg"), b"img").unwrap();

        assert!(is_manga_chapter_cached_in(&dir, "ext-a", "ch/1"));
        assert!(delete_manga_chapter_cache_in(&dir, "ext-a", "ch/1").unwrap());
        assert!(!is_manga_chapter_cached_in(&dir, "ext-a", "ch/1"));
        assert!(!delete_manga_chapter_cache_in(&dir, "ext-a", "ch/1").unwrap());

        assert_eq!(delete_extension_manga_cache_in(&dir, "ext-a").unwrap(), 1);
        assert!(!is_manga_chapter_cached_in(&dir, "ext-a", "ch/2"));
        assert!(is_manga_chapter_cached_in(&dir, "ext-b", "ch/3"));

        assert_eq!(clear_all_manga_cache_in(&dir).unwrap(), 1);
        assert!(!dir.exists());
    }
}
