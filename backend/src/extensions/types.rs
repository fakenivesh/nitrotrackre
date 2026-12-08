use std::collections::HashMap;

use serde::{Deserialize, Deserializer, Serialize};

fn null_to_default<'de, D, T>(deserializer: D) -> Result<T, D::Error>
where
    T: Default + Deserialize<'de>,
    D: Deserializer<'de>,
{
    Ok(Option::<T>::deserialize(deserializer)?.unwrap_or_default())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ExtensionType {
    OnlinestreamProvider,
    MangaProvider,
    AnimeTorrentProvider,
}

impl ExtensionType {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::OnlinestreamProvider => "onlinestream-provider",
            Self::MangaProvider => "manga-provider",
            Self::AnimeTorrentProvider => "anime-torrent-provider",
        }
    }

    pub fn parse(value: &str) -> Result<Self, String> {
        match value {
            "onlinestream-provider" => Ok(Self::OnlinestreamProvider),
            "manga-provider" => Ok(Self::MangaProvider),
            "anime-torrent-provider" => Ok(Self::AnimeTorrentProvider),
            other => Err(format!(
                "Unsupported Seanime extension type '{other}'. Only onlinestream-provider, manga-provider, and anime-torrent-provider are supported."
            )),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ExtensionLanguage {
    #[default]
    Javascript,
    Typescript,
}

impl ExtensionLanguage {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Javascript => "javascript",
            Self::Typescript => "typescript",
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UserConfigField {
    #[serde(default)]
    pub r#type: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub default: String,
    #[serde(default, deserialize_with = "null_to_default")]
    pub options: Vec<UserConfigOption>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UserConfigOption {
    #[serde(default)]
    pub value: String,
    #[serde(default)]
    pub label: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UserConfig {
    #[serde(default)]
    pub requires_config: bool,
    #[serde(default)]
    pub version: i64,
    #[serde(default, deserialize_with = "null_to_default")]
    pub fields: Vec<UserConfigField>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExtensionManifest {
    pub id: String,
    pub name: String,
    pub version: String,
    #[serde(default)]
    pub manifest_uri: String,
    #[serde(default)]
    pub language: ExtensionLanguage,
    pub r#type: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub author: String,
    #[serde(default)]
    pub icon: String,
    #[serde(default)]
    pub website: String,
    #[serde(default)]
    pub readme: String,
    #[serde(default)]
    pub notes: String,
    #[serde(default = "default_lang")]
    pub lang: String,
    #[serde(default)]
    pub user_config: Option<UserConfig>,
    #[serde(default)]
    pub payload: String,
    #[serde(default, rename = "payloadURI")]
    pub payload_uri: String,
    #[serde(default)]
    pub is_development: bool,
}

fn default_lang() -> String {
    "en".to_owned()
}

// =============================================================================
// Shared media payload sent to Seanime providers

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FuzzyDate {
    pub year: i32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub month: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub day: Option<i32>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExtensionMedia {
    pub id: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id_mal: Option<i64>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub status: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub format: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub english_title: Option<String>,
    #[serde(default)]
    pub romaji_title: String,
    #[serde(default)]
    pub episode_count: i32,
    #[serde(default)]
    pub absolute_season_offset: i32,
    #[serde(default)]
    pub synonyms: Vec<String>,
    #[serde(default)]
    pub is_adult: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub start_date: Option<FuzzyDate>,
}

// =============================================================================
// onlinestream-provider

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OnlineStreamSettings {
    #[serde(default, deserialize_with = "null_to_default")]
    pub episode_servers: Vec<String>,
    #[serde(default)]
    pub supports_dub: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OnlineStreamSearchOptions {
    pub media: ExtensionMedia,
    pub query: String,
    pub dub: bool,
    pub year: i32,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OnlineStreamSearchResult {
    #[serde(default, deserialize_with = "null_to_default")]
    pub id: String,
    #[serde(default, deserialize_with = "null_to_default")]
    pub title: String,
    #[serde(default, deserialize_with = "null_to_default")]
    pub url: String,
    #[serde(default, deserialize_with = "null_to_default")]
    pub sub_or_dub: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EpisodeDetails {
    #[serde(default, deserialize_with = "null_to_default")]
    pub provider: String,
    #[serde(default, deserialize_with = "null_to_default")]
    pub id: String,
    #[serde(default)]
    pub number: i32,
    #[serde(default, deserialize_with = "null_to_default")]
    pub url: String,
    #[serde(default, deserialize_with = "null_to_default")]
    pub title: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VideoSubtitle {
    #[serde(default, deserialize_with = "null_to_default")]
    pub id: String,
    #[serde(default, deserialize_with = "null_to_default")]
    pub url: String,
    #[serde(default, deserialize_with = "null_to_default")]
    pub language: String,
    #[serde(default)]
    pub is_default: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VideoSource {
    #[serde(default, deserialize_with = "null_to_default")]
    pub url: String,
    #[serde(default, deserialize_with = "null_to_default")]
    pub r#type: String,
    #[serde(default, deserialize_with = "null_to_default")]
    pub label: String,
    #[serde(default, deserialize_with = "null_to_default")]
    pub quality: String,
    #[serde(default, deserialize_with = "null_to_default")]
    pub subtitles: Vec<VideoSubtitle>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EpisodeServer {
    #[serde(default, deserialize_with = "null_to_default")]
    pub provider: String,
    #[serde(default, deserialize_with = "null_to_default")]
    pub server: String,
    #[serde(default, deserialize_with = "null_to_default")]
    pub headers: HashMap<String, String>,
    #[serde(default, deserialize_with = "null_to_default")]
    pub video_sources: Vec<VideoSource>,
}

// =============================================================================
// manga-provider

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MangaSettings {
    #[serde(default)]
    pub supports_multi_scanlator: bool,
    #[serde(default)]
    pub supports_multi_language: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MangaSearchOptions {
    pub query: String,
    pub year: i32,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MangaSearchResult {
    #[serde(default, deserialize_with = "null_to_default")]
    pub provider: String,
    #[serde(default, deserialize_with = "null_to_default")]
    pub id: String,
    #[serde(default, deserialize_with = "null_to_default")]
    pub title: String,
    #[serde(default, deserialize_with = "null_to_default")]
    pub synonyms: Vec<String>,
    #[serde(default)]
    pub year: i32,
    #[serde(default, deserialize_with = "null_to_default")]
    pub image: String,
    #[serde(default, deserialize_with = "null_to_default")]
    pub image_headers: HashMap<String, String>,
    #[serde(default)]
    pub search_rating: f64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChapterDetails {
    #[serde(default, deserialize_with = "null_to_default")]
    pub provider: String,
    #[serde(default, deserialize_with = "null_to_default")]
    pub id: String,
    #[serde(default, deserialize_with = "null_to_default")]
    pub url: String,
    #[serde(default, deserialize_with = "null_to_default")]
    pub title: String,
    #[serde(default, deserialize_with = "null_to_default")]
    pub chapter: String,
    #[serde(default)]
    pub index: usize,
    #[serde(default, deserialize_with = "null_to_default")]
    pub scanlator: String,
    #[serde(default, deserialize_with = "null_to_default")]
    pub language: String,
    #[serde(default)]
    pub rating: i32,
    #[serde(default, deserialize_with = "null_to_default")]
    pub updated_at: String,
    #[serde(default, rename = "localIsPDF")]
    pub local_is_pdf: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChapterPage {
    #[serde(default, deserialize_with = "null_to_default")]
    pub provider: String,
    #[serde(default, deserialize_with = "null_to_default")]
    pub url: String,
    #[serde(default)]
    pub index: usize,
    #[serde(default, deserialize_with = "null_to_default")]
    pub headers: HashMap<String, String>,
}

// =============================================================================
// anime-torrent-provider

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AnimeTorrentProviderSettings {
    #[serde(default)]
    pub can_smart_search: bool,
    #[serde(default, deserialize_with = "null_to_default")]
    pub smart_search_filters: Vec<String>,
    #[serde(default)]
    pub supports_adult: bool,
    #[serde(default, deserialize_with = "null_to_default")]
    pub r#type: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AnimeTorrentSearchOptions {
    pub media: ExtensionMedia,
    pub query: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AnimeTorrentSmartSearchOptions {
    pub media: ExtensionMedia,
    pub query: String,
    pub batch: bool,
    pub episode_number: i32,
    pub resolution: String,
    #[serde(rename = "anidbAID")]
    pub anidb_aid: i64,
    #[serde(rename = "anidbEID")]
    pub anidb_eid: i64,
    pub best_releases: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AnimeTorrent {
    #[serde(default, deserialize_with = "null_to_default")]
    pub provider: String,
    #[serde(default, deserialize_with = "null_to_default")]
    pub name: String,
    #[serde(default, deserialize_with = "null_to_default")]
    pub date: String,
    #[serde(default)]
    pub size: i64,
    #[serde(default, deserialize_with = "null_to_default")]
    pub formatted_size: String,
    #[serde(default)]
    pub seeders: i32,
    #[serde(default)]
    pub leechers: i32,
    #[serde(default)]
    pub download_count: i32,
    #[serde(default, deserialize_with = "null_to_default")]
    pub link: String,
    #[serde(default, deserialize_with = "null_to_default")]
    pub download_url: String,
    #[serde(default, deserialize_with = "null_to_default")]
    pub magnet_link: String,
    #[serde(default, deserialize_with = "null_to_default")]
    pub info_hash: String,
    #[serde(default, deserialize_with = "null_to_default")]
    pub resolution: String,
    #[serde(default)]
    pub is_batch: bool,
    #[serde(default)]
    pub episode_number: i32,
    #[serde(default, deserialize_with = "null_to_default")]
    pub release_group: String,
    #[serde(default)]
    pub is_best_release: bool,
    #[serde(default)]
    pub confirmed: bool,
}
