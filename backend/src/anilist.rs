use std::{io, process::Command};

use serde_json::Value;

#[derive(Debug, Clone)]
pub struct AniListEntry {
    pub media_id: i64,
    pub media_type: String,
    pub title: String,
    pub year: Option<i32>,
    pub cover_url: Option<String>,
    pub total: Option<f64>,
    pub progress: f64,
    pub score: Option<f64>,
    pub status: String,
    pub anilist_url: String,
}

pub fn fetch_user_list(username: &str) -> Result<Vec<AniListEntry>, String> {
    let query = r#"query ($name: String) { MediaListCollection(userName: $name, type: ANIME) { lists { entries { status score progress media { id type title { romaji english } startDate { year } episodes chapters coverImage { large } siteUrl } } } } }"#;
    let manga_query = r#"query ($name: String) { MediaListCollection(userName: $name, type: MANGA) { lists { entries { status score progress media { id type title { romaji english } startDate { year } episodes chapters volumes coverImage { large } siteUrl } } } } }"#;
    let mut entries = Vec::new();
    for (media_type, query) in [("ANIME", query), ("MANGA", manga_query)] {
        let payload = serde_json::json!({ "query": query, "variables": { "name": username } });
        let output = Command::new("curl")
            .args(["-sS", "--fail", "--max-time", "30", "-H", "Content-Type: application/json", "-H", "Accept: application/json", "--data-binary", &payload.to_string(), "https://graphql.anilist.co"])
            .output()
            .map_err(|e| format!("Could not start curl: {e}"))?;
        if !output.status.success() {
            return Err(format!("AniList request failed: {}", String::from_utf8_lossy(&output.stderr).trim()));
        }
        let response: Value = serde_json::from_slice(&output.stdout)
            .map_err(|e| format!("Could not read AniList response: {e}"))?;
        if let Some(errors) = response.get("errors") {
            return Err(format!("AniList error: {errors}"));
        }
        let groups = response.pointer("/data/MediaListCollection/lists")
            .and_then(Value::as_array).ok_or_else(|| format!("AniList returned no {media_type} list for '{username}'"))?;
        for entry in groups.iter().flat_map(|group| group.get("entries").and_then(Value::as_array).into_iter().flatten()) {
            let Some(media) = entry.get("media") else { continue };
            let id = media.get("id").and_then(Value::as_i64).ok_or("AniList entry has no media ID")?;
            let title = media.pointer("/title/english").and_then(Value::as_str)
                .or_else(|| media.pointer("/title/romaji").and_then(Value::as_str))
                .unwrap_or("Untitled").to_owned();
            let total = if media_type == "ANIME" { media.get("episodes") } else { media.get("chapters") }
                .and_then(Value::as_f64);
            let status = match entry.get("status").and_then(Value::as_str).unwrap_or("PLANNING") {
                "COMPLETED" => "completed", "CURRENT" | "REPEATING" => "in_progress",
                "PAUSED" => "on_hold", "DROPPED" => "dropped", _ => "planned",
            }.to_owned();
            entries.push(AniListEntry {
                media_id: id,
                media_type: if media_type == "ANIME" { "anime" } else { "manga" }.into(),
                title,
                year: media.pointer("/startDate/year").and_then(Value::as_i64).map(|n| n as i32),
                cover_url: media.pointer("/coverImage/large").and_then(Value::as_str).map(str::to_owned),
                total,
                progress: entry.get("progress").and_then(Value::as_f64).unwrap_or(0.0),
                score: entry.get("score").and_then(Value::as_f64).filter(|n| *n > 0.0).map(|n| n / 10.0),
                status,
                anilist_url: media.get("siteUrl").and_then(Value::as_str).map(str::to_owned)
                    .unwrap_or_else(|| format!("https://anilist.co/{}/{id}", media_type.to_lowercase())),
            });
        }
    }
    if entries.is_empty() { return Err(format!("No anime or manga entries found for '{username}'")); }
    Ok(entries)
}

pub fn validate_username(username: &str) -> io::Result<()> {
    if username.trim().is_empty() || username.contains(['\n', '\r']) {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "Enter a valid AniList username"));
    }
    Ok(())
}
