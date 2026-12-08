use std::{
    collections::HashMap,
    fs,
    path::{Path, PathBuf},
};

use super::types::{ExtensionLanguage, ExtensionManifest, ExtensionType};

const USER_AGENT: &str =
    "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/126.0.0.0 Safari/537.36";

pub fn validate_extension_id(id: &str) -> Result<(), String> {
    if id.is_empty()
        || !id
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || ch == '-' || ch == '_' || ch == '.')
        || id.starts_with('.')
    {
        return Err(format!("Invalid extension id '{id}'"));
    }
    Ok(())
}

pub fn load_text_source(source: &str) -> Result<String, String> {
    let trimmed = source.trim();
    if trimmed.is_empty() {
        return Err("Source path or URL cannot be empty".into());
    }

    if trimmed.starts_with("http://") || trimmed.starts_with("https://") {
        let agent = ureq::Agent::config_builder()
            .timeout_global(Some(std::time::Duration::from_secs(30)))
            .build()
            .new_agent();
        let mut response = agent
            .get(trimmed)
            .header("User-Agent", USER_AGENT)
            .call()
            .map_err(|err| format!("Failed to fetch {trimmed}: {err}"))?;
        response
            .body_mut()
            .read_to_string()
            .map_err(|err| format!("Failed to read response from {trimmed}: {err}"))
    } else {
        let path = Path::new(trimmed);
        fs::read_to_string(path)
            .map_err(|err| format!("Failed to read file {}: {err}", path.display()))
    }
}

pub fn load_manifest_and_payload(source: &str) -> Result<(ExtensionManifest, String, String), String> {
    let raw_manifest = load_text_source(source)?;
    let mut manifest: ExtensionManifest = serde_json::from_str(&raw_manifest)
        .map_err(|err| format!("Invalid manifest.json: {err}"))?;

    validate_extension_id(&manifest.id)?;
    ExtensionType::parse(&manifest.r#type)?;

    if manifest.manifest_uri.is_empty() && (source.starts_with("http://") || source.starts_with("https://")) {
        manifest.manifest_uri = source.trim().to_owned();
    }

    let payload = if !manifest.payload.trim().is_empty() {
        manifest.payload.clone()
    } else if !manifest.payload_uri.trim().is_empty() {
        resolve_payload(&manifest.payload_uri, source)?
    } else {
        return Err("Extension manifest has neither 'payload' nor 'payloadURI'".into());
    };

    let canonical_manifest_json = serde_json::to_string_pretty(&manifest)
        .map_err(|err| format!("Failed to serialize manifest: {err}"))?;

    Ok((manifest, payload, canonical_manifest_json))
}

fn resolve_payload(payload_uri: &str, manifest_source: &str) -> Result<String, String> {
    if payload_uri.starts_with("http://") || payload_uri.starts_with("https://") {
        return load_text_source(payload_uri);
    }

    let payload_path = Path::new(payload_uri);
    if payload_path.is_absolute() {
        return load_text_source(payload_uri);
    }

    if manifest_source.starts_with("http://") || manifest_source.starts_with("https://") {
        let base = manifest_source
            .rsplit_once('/')
            .map(|(prefix, _)| prefix)
            .unwrap_or(manifest_source);
        return load_text_source(&format!("{base}/{}", payload_uri.trim_start_matches("./")));
    }

    let resolved = Path::new(manifest_source)
        .parent()
        .map(|parent| parent.join(payload_path))
        .unwrap_or_else(|| payload_path.to_path_buf());
    fs::read_to_string(&resolved)
        .map_err(|err| format!("Failed to read payload {}: {err}", resolved.display()))
}

pub fn payload_filename(language: ExtensionLanguage) -> &'static str {
    match language {
        ExtensionLanguage::Javascript => "code.js",
        ExtensionLanguage::Typescript => "code.ts",
    }
}

pub fn extension_dir(base_dir: &Path, id: &str) -> PathBuf {
    base_dir.join(id)
}

pub fn save_extension_files(
    base_dir: &Path,
    manifest: &ExtensionManifest,
    manifest_json: &str,
    payload: &str,
) -> Result<(), String> {
    validate_extension_id(&manifest.id)?;
    let dir = extension_dir(base_dir, &manifest.id);
    fs::create_dir_all(&dir)
        .map_err(|err| format!("Failed to create extension directory {}: {err}", dir.display()))?;
    fs::write(dir.join("manifest.json"), manifest_json)
        .map_err(|err| format!("Failed to write manifest.json: {err}"))?;
    fs::write(dir.join(payload_filename(manifest.language)), payload)
        .map_err(|err| format!("Failed to write payload: {err}"))?;
    Ok(())
}

pub fn remove_extension_files(base_dir: &Path, id: &str) -> Result<(), String> {
    validate_extension_id(id)?;
    let dir = extension_dir(base_dir, id);
    if dir.exists() {
        fs::remove_dir_all(&dir)
            .map_err(|err| format!("Failed to remove {}: {err}", dir.display()))?;
    }
    Ok(())
}

pub fn read_payload_for_manifest(base_dir: &Path, manifest: &ExtensionManifest) -> Result<String, String> {
    validate_extension_id(&manifest.id)?;
    let dir = extension_dir(base_dir, &manifest.id);
    let primary = dir.join(payload_filename(manifest.language));
    if primary.is_file() {
        return fs::read_to_string(&primary)
            .map_err(|err| format!("Failed to read {}: {err}", primary.display()));
    }
    if !manifest.payload.trim().is_empty() {
        return Ok(manifest.payload.clone());
    }
    Err(format!(
        "Missing payload file for extension '{}' in {}",
        manifest.id,
        dir.display()
    ))
}

/// Apply Seanime `{{fieldName}}` template substitutions and return the effective preference map.
pub fn resolve_preferences_and_payload(
    manifest: &ExtensionManifest,
    raw_payload: &str,
    saved_prefs: &HashMap<String, String>,
) -> (HashMap<String, String>, String) {
    let mut effective = saved_prefs.clone();
    let mut payload = raw_payload.to_owned();

    if let Some(config) = &manifest.user_config {
        for field in &config.fields {
            let value = effective
                .get(&field.name)
                .cloned()
                .unwrap_or_else(|| field.default.clone());
            payload = payload.replace(&format!("{{{{{}}}}}", field.name), &value);
            effective.entry(field.name.clone()).or_insert(value);
        }
    }

    (effective, payload)
}

pub fn user_config_hint(manifest_json: &str) -> String {
    serde_json::from_str::<ExtensionManifest>(manifest_json)
        .ok()
        .and_then(|m| m.user_config)
        .map(|cfg| {
            cfg.fields
                .iter()
                .map(|f| format!("{} (default: {})", f.name, f.default))
                .collect::<Vec<_>>()
                .join(", ")
        })
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "Enter key=value".into())
}
