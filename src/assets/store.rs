use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result, bail};

/// Uploaded files on disk, under one directory with a folder per server.
///
/// File names are made here, never taken from Discord, and every path is checked to stay inside
/// the directory, so a stored name can never reach another file.
pub struct AssetFiles {
    dir: PathBuf,
    counter: AtomicU64,
}

impl AssetFiles {
    /// Opens the upload directory, creating it if it is missing.
    ///
    /// # Errors
    /// Returns an error if the directory cannot be created.
    pub fn open(dir: &Path) -> Result<Self> {
        std::fs::create_dir_all(dir)
            .with_context(|| format!("failed to create the upload directory {}", dir.display()))?;
        Ok(Self {
            dir: dir.to_path_buf(),
            counter: AtomicU64::new(0),
        })
    }

    /// A new, unused file name for a server's upload, such as `123/1734567890123-0.png`.
    pub fn new_file_name(&self, guild_id: i64, extension: &str) -> String {
        let millis = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|elapsed| elapsed.as_millis())
            .unwrap_or_default();
        let count = self.counter.fetch_add(1, Ordering::Relaxed);
        format!("{guild_id}/{millis}-{count}.{extension}")
    }

    /// Writes a file under a name from [`AssetFiles::new_file_name`].
    ///
    /// # Errors
    /// Returns an error if the name is not one this store makes or the write fails.
    pub async fn write(&self, file_name: &str, bytes: &[u8]) -> Result<()> {
        let path = self.path_of(file_name)?;
        if let Some(parent) = path.parent() {
            tokio::fs::create_dir_all(parent)
                .await
                .with_context(|| format!("failed to create {}", parent.display()))?;
        }
        tokio::fs::write(&path, bytes)
            .await
            .with_context(|| format!("failed to write {}", path.display()))
    }

    /// Reads a stored file.
    ///
    /// # Errors
    /// Returns an error if the name is not one this store makes or the file cannot be read.
    pub async fn read(&self, file_name: &str) -> Result<Vec<u8>> {
        let path = self.path_of(file_name)?;
        tokio::fs::read(&path)
            .await
            .with_context(|| format!("failed to read {}", path.display()))
    }

    /// Deletes a stored file. A file that is already gone is not an error; any other failure is
    /// logged, because the database no longer points at it.
    pub async fn delete(&self, file_name: &str) {
        let Ok(path) = self.path_of(file_name) else {
            return;
        };
        match tokio::fs::remove_file(&path).await {
            Ok(()) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => {
                tracing::warn!(%error, path = %path.display(), "failed to delete an upload")
            }
        }
    }

    /// The path of a stored name, refusing anything but `<digits>/<digits>-<digits>.<png|jpg>`.
    fn path_of(&self, file_name: &str) -> Result<PathBuf> {
        if !is_store_name(file_name) {
            bail!("{file_name:?} is not an upload file name");
        }
        Ok(self.dir.join(file_name))
    }
}

/// Whether a name has the exact shape [`AssetFiles::new_file_name`] makes.
fn is_store_name(file_name: &str) -> bool {
    let digits = |text: &str| !text.is_empty() && text.chars().all(|c| c.is_ascii_digit());
    let Some((guild, rest)) = file_name.split_once('/') else {
        return false;
    };
    let Some((stem, extension)) = rest.rsplit_once('.') else {
        return false;
    };
    let Some((millis, count)) = stem.split_once('-') else {
        return false;
    };
    digits(guild) && digits(millis) && digits(count) && matches!(extension, "png" | "jpg")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_names_the_store_makes_are_accepted() {
        let dir = std::env::temp_dir().join("rune-bingo-asset-names");
        let files = AssetFiles::open(&dir).unwrap();
        let made = files.new_file_name(42, "png");

        assert!(made.starts_with("42/"));
        assert!(is_store_name(&made));
        assert_ne!(made, files.new_file_name(42, "png"));
        for bad in [
            "../x.png",
            "42/../../x.png",
            "42/1-2.svg",
            "/etc/passwd",
            "42\\1-2.png",
            "42/1-2",
        ] {
            assert!(!is_store_name(bad), "{bad}");
        }
    }

    #[tokio::test]
    async fn files_round_trip_and_delete() {
        let dir = std::env::temp_dir().join(format!("rune-bingo-assets-{}", std::process::id()));
        let files = AssetFiles::open(&dir).unwrap();
        let name = files.new_file_name(7, "jpg");

        files.write(&name, b"bytes").await.unwrap();
        assert_eq!(files.read(&name).await.unwrap(), b"bytes");
        files.delete(&name).await;
        files.delete(&name).await;

        assert!(files.read(&name).await.is_err());
        let _ = std::fs::remove_dir_all(dir);
    }
}
