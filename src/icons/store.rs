use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::icons::{Entry, IconStore};

/// What is recorded next to each cached icon.
#[derive(Debug, Serialize, Deserialize)]
struct Meta {
    name: String,
    checked_at: DateTime<Utc>,
    found: bool,
}

/// Keeps fetched icons as files in a directory: `<key>.png` for the image and `<key>.json` for
/// when it was checked, so the cache survives restarts and needs no database.
pub struct DiskIconStore {
    dir: PathBuf,
}

impl DiskIconStore {
    /// Opens the cache in `dir`, creating the directory if needed.
    ///
    /// # Errors
    /// Returns an error if the directory cannot be created.
    pub fn open(dir: &Path) -> Result<Self> {
        std::fs::create_dir_all(dir)
            .with_context(|| format!("failed to create the icon cache at {}", dir.display()))?;
        Ok(Self {
            dir: dir.to_path_buf(),
        })
    }

    fn path(&self, name: &str, extension: &str) -> PathBuf {
        self.dir.join(format!("{}.{extension}", cache_key(name)))
    }
}

/// A file name for a cached icon that is safe on every system: the item name in lower case with
/// anything but letters and digits turned into dashes, then a hash of the exact name so names
/// that clean up alike do not share a file.
pub fn cache_key(name: &str) -> String {
    let mut slug = String::new();
    for character in name.to_lowercase().chars() {
        if character.is_ascii_alphanumeric() {
            slug.push(character);
        } else if !slug.ends_with('-') {
            slug.push('-');
        }
    }
    let slug: String = slug.trim_matches('-').chars().take(60).collect();
    let mut hash: u32 = 0x811c_9dc5;
    for byte in name.bytes() {
        hash ^= u32::from(byte);
        hash = hash.wrapping_mul(0x0100_0193);
    }
    format!("{slug}-{hash:08x}")
}

impl IconStore for DiskIconStore {
    fn load(&self, name: &str) -> Option<Entry> {
        let meta: Meta =
            serde_json::from_slice(&std::fs::read(self.path(name, "json")).ok()?).ok()?;
        if meta.name != name {
            return None;
        }
        let png = if meta.found {
            Some(std::fs::read(self.path(name, "png")).ok()?)
        } else {
            None
        };
        Some(Entry {
            png,
            checked_at: meta.checked_at,
        })
    }

    fn save(&self, name: &str, entry: &Entry) -> Result<()> {
        if let Some(png) = &entry.png {
            std::fs::write(self.path(name, "png"), png)
                .with_context(|| format!("failed to write the icon for {name:?}"))?;
        }
        let meta = Meta {
            name: name.to_string(),
            checked_at: entry.checked_at,
            found: entry.png.is_some(),
        };
        std::fs::write(self.path(name, "json"), serde_json::to_vec(&meta)?)
            .with_context(|| format!("failed to record the icon for {name:?}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_are_safe_file_names_and_differ_for_different_names() {
        let key = cache_key("Devourer's nexus (unattuned)");

        assert!(key.starts_with("devourer-s-nexus-unattuned-"));
        assert!(key.chars().all(|c| c.is_ascii_alphanumeric() || c == '-'));
        assert_ne!(cache_key("Bandos hilt"), cache_key("bandos hilt"));
        assert_eq!(cache_key("Bandos hilt"), cache_key("Bandos hilt"));
    }

    #[test]
    fn entries_survive_a_round_trip_through_the_directory() {
        let dir = std::env::temp_dir().join(format!("rune-bingo-icons-{}", std::process::id()));
        let store = DiskIconStore::open(&dir).unwrap();
        let checked_at: DateTime<Utc> = "2027-01-30T00:00:00Z".parse().unwrap();
        let found = Entry {
            png: Some(vec![1, 2, 3]),
            checked_at,
        };
        let missing = Entry {
            png: None,
            checked_at,
        };

        store.save("Bandos hilt", &found).unwrap();
        store.save("Zuk cape", &missing).unwrap();

        assert_eq!(store.load("Bandos hilt"), Some(found));
        assert_eq!(store.load("Zuk cape"), Some(missing));
        assert_eq!(store.load("Never fetched"), None);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
