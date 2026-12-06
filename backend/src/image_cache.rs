//! Shared persistent cache for remote cover images.

use std::{io, path::PathBuf, process::Command, sync::atomic::{AtomicU64, Ordering}};

#[derive(Debug, Default, Clone, Copy)]
pub struct ImageCache;

impl ImageCache {
    /// Return the stable cache location for a URL, creating the cache directory.
    pub fn path_for(&self, url: &str) -> io::Result<PathBuf> {
        let cache_root = std::env::var_os("XDG_CACHE_HOME")
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".cache")))
            .unwrap_or_else(std::env::temp_dir);
        let directory = cache_root.join("nitrotrack").join("covers");
        std::fs::create_dir_all(&directory)?;

        // Stable FNV-1a naming keeps cached URLs reusable across launches.
        let hash = url.as_bytes().iter().fold(0xcbf29ce484222325_u64, |hash, byte| {
            (hash ^ u64::from(*byte)).wrapping_mul(0x100000001b3)
        });
        let path_part = url.split(['?', '#']).next().unwrap_or(url);
        let extension = path_part.rsplit('/').next()
            .and_then(|name| name.rsplit_once('.').map(|(_, ext)| ext))
            .filter(|ext| !ext.is_empty() && ext.len() <= 8 && ext.chars().all(|ch| ch.is_ascii_alphanumeric()))
            .unwrap_or("img");
        Ok(directory.join(format!("{hash:016x}.{extension}")))
    }

    /// Fetch a remote image once and atomically publish it in the shared cache.
    /// Local cover paths should be used directly by callers and are not cached.
    pub fn get_or_fetch(&self, url: &str) -> io::Result<PathBuf> {
        let cached = self.path_for(url)?;
        if cached.is_file() {
            return Ok(cached);
        }

        static TEMP_ID: AtomicU64 = AtomicU64::new(0);
        let temp = cached.with_extension(format!(
            "download-{}-{}", std::process::id(), TEMP_ID.fetch_add(1, Ordering::Relaxed)
        ));
        let output = Command::new("curl")
            .args(["--fail", "--location", "--silent", "--show-error", "--max-time", "30", "--output"])
            .arg(&temp).arg(url).output()?;
        if !output.status.success() {
            let _ = std::fs::remove_file(&temp);
            return Err(io::Error::other(String::from_utf8_lossy(&output.stderr).trim().to_owned()));
        }
        match std::fs::rename(&temp, &cached) {
            Ok(()) => Ok(cached),
            Err(_) if cached.is_file() => { let _ = std::fs::remove_file(&temp); Ok(cached) }
            Err(error) => { let _ = std::fs::remove_file(&temp); Err(error) }
        }
    }
}
