pub mod live;
pub mod store;

use std::collections::HashMap;
use std::sync::Arc;

use anyhow::Result;
use chrono::{DateTime, Duration, Utc};

/// How long a fetched icon is used before it is fetched again, so the cache is refreshed about
/// once or twice a month.
pub const REFRESH_AFTER: Duration = Duration::days(21);

/// How long the wiki having no image for a name is trusted before asking again.
pub const MISSING_RETRY: Duration = Duration::hours(12);

/// The most file titles asked about in one wiki request, the MediaWiki limit.
pub const BATCH: usize = 50;

/// The largest icon file accepted from the wiki.
pub const MAX_ICON_BYTES: usize = 2 * 1024 * 1024;

/// An icon ready to draw: its PNG file and native size in pixels.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IconImage {
    pub png: Arc<Vec<u8>>,
    pub width: u32,
    pub height: u32,
}

/// What the cache knows about one name: the PNG the wiki had, or `None` if it had no image, and
/// when that was checked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub png: Option<Vec<u8>>,
    pub checked_at: DateTime<Utc>,
}

/// Where fetched icons are kept between runs.
pub trait IconStore: Send + Sync {
    fn load(&self, name: &str) -> Option<Entry>;
    fn save(&self, name: &str, entry: &Entry) -> Result<()>;
}

/// Where icons are fetched from: the wiki, or a fake in tests.
pub trait IconSource {
    /// Looks up file titles such as `File:Bandos hilt.png`, returning each requested title with
    /// the URL of its image, or `None` if the wiki has no such file.
    async fn image_urls(&self, titles: &[String]) -> Result<HashMap<String, Option<String>>>;

    /// Downloads one image found by [`IconSource::image_urls`].
    async fn download(&self, url: &str) -> Result<Vec<u8>>;
}

/// What one round of fetching did.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct FetchReport {
    pub fetched: usize,
    pub missing: usize,
    pub failed: usize,
}

/// The wiki file title holding an item's inventory icon.
pub fn file_title(name: &str) -> String {
    format!("File:{}.png", name.trim())
}

/// Whether a name should be fetched now: never fetched, an icon older than [`REFRESH_AFTER`], or
/// a miss older than [`MISSING_RETRY`].
pub fn needs_fetch(entry: Option<&Entry>, now: DateTime<Utc>) -> bool {
    match entry {
        None => true,
        Some(Entry {
            png: Some(_),
            checked_at,
        }) => now - *checked_at >= REFRESH_AFTER,
        Some(Entry {
            png: None,
            checked_at,
        }) => now - *checked_at >= MISSING_RETRY,
    }
}

/// Reads the width and height from a PNG file's header, or `None` if it is not a PNG.
pub fn png_size(bytes: &[u8]) -> Option<(u32, u32)> {
    const SIGNATURE: &[u8] = b"\x89PNG\r\n\x1a\n";
    if bytes.len() < 24 || !bytes.starts_with(SIGNATURE) || &bytes[12..16] != b"IHDR" {
        return None;
    }
    let width = u32::from_be_bytes(bytes[16..20].try_into().ok()?);
    let height = u32::from_be_bytes(bytes[20..24].try_into().ok()?);
    (width > 0 && height > 0).then_some((width, height))
}

/// The icon a cache entry holds, if it holds a usable PNG.
pub fn image_of(entry: &Entry) -> Option<IconImage> {
    let png = entry.png.as_ref()?;
    let (width, height) = png_size(png)?;
    Some(IconImage {
        png: Arc::new(png.clone()),
        width,
        height,
    })
}

/// Fetches the icons for `names` and stores what it finds, in batches of [`BATCH`].
///
/// A name the wiki has no file for is stored as a miss, so it is not asked about again for a
/// while. A failed lookup or download is logged and leaves any icon already cached in place, and
/// a downloaded file that is not a PNG of reasonable size counts as a failure.
pub async fn fetch(
    source: &impl IconSource,
    store: &dyn IconStore,
    names: &[String],
    now: DateTime<Utc>,
) -> FetchReport {
    let mut report = FetchReport::default();
    for batch in names.chunks(BATCH) {
        let titles: Vec<String> = batch.iter().map(|name| file_title(name)).collect();
        let urls = match source.image_urls(&titles).await {
            Ok(urls) => urls,
            Err(error) => {
                tracing::warn!(%error, count = batch.len(), "failed to look up icons on the wiki");
                report.failed += batch.len();
                continue;
            }
        };
        for (name, title) in batch.iter().zip(&titles) {
            let entry = match urls.get(title).cloned().flatten() {
                None => {
                    tracing::info!(item = %name, "the wiki has no icon for this item");
                    report.missing += 1;
                    Entry {
                        png: None,
                        checked_at: now,
                    }
                }
                Some(url) => match source.download(&url).await {
                    Ok(png) if png.len() <= MAX_ICON_BYTES && png_size(&png).is_some() => {
                        report.fetched += 1;
                        Entry {
                            png: Some(png),
                            checked_at: now,
                        }
                    }
                    Ok(_) => {
                        tracing::warn!(item = %name, %url, "the wiki icon is not a usable PNG");
                        report.failed += 1;
                        continue;
                    }
                    Err(error) => {
                        tracing::warn!(%error, item = %name, "failed to download an icon");
                        report.failed += 1;
                        continue;
                    }
                },
            };
            if let Err(error) = store.save(name, &entry) {
                tracing::warn!(%error, item = %name, "failed to cache an icon");
            }
        }
    }
    report
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use super::*;
    use crate::render::raster::tests::square_png;

    #[derive(Default)]
    struct MemoryStore {
        entries: Mutex<HashMap<String, Entry>>,
    }

    impl IconStore for MemoryStore {
        fn load(&self, name: &str) -> Option<Entry> {
            self.entries.lock().unwrap().get(name).cloned()
        }

        fn save(&self, name: &str, entry: &Entry) -> Result<()> {
            self.entries
                .lock()
                .unwrap()
                .insert(name.to_string(), entry.clone());
            Ok(())
        }
    }

    #[derive(Default)]
    struct FakeWiki {
        files: HashMap<String, Vec<u8>>,
        lookups: Mutex<Vec<usize>>,
        fail_lookups: bool,
    }

    impl IconSource for FakeWiki {
        async fn image_urls(&self, titles: &[String]) -> Result<HashMap<String, Option<String>>> {
            self.lookups.lock().unwrap().push(titles.len());
            if self.fail_lookups {
                anyhow::bail!("wiki is down");
            }
            Ok(titles
                .iter()
                .map(|title| {
                    let url = self.files.contains_key(title).then(|| title.clone());
                    (title.clone(), url)
                })
                .collect())
        }

        async fn download(&self, url: &str) -> Result<Vec<u8>> {
            Ok(self.files.get(url).cloned().unwrap_or_default())
        }
    }

    fn at(text: &str) -> DateTime<Utc> {
        text.parse().unwrap()
    }

    #[test]
    fn titles_name_the_png_file() {
        assert_eq!(file_title(" Bandos hilt "), "File:Bandos hilt.png");
    }

    #[test]
    fn icons_are_refreshed_after_three_weeks_and_misses_after_half_a_day() {
        let now = at("2027-01-30T00:00:00Z");
        let icon = |checked: &str| Entry {
            png: Some(vec![1]),
            checked_at: at(checked),
        };
        let miss = |checked: &str| Entry {
            png: None,
            checked_at: at(checked),
        };

        assert!(needs_fetch(None, now));
        assert!(!needs_fetch(Some(&icon("2027-01-10T00:00:00Z")), now));
        assert!(needs_fetch(Some(&icon("2027-01-09T00:00:00Z")), now));
        assert!(!needs_fetch(Some(&miss("2027-01-29T13:00:00Z")), now));
        assert!(needs_fetch(Some(&miss("2027-01-29T11:00:00Z")), now));
    }

    #[test]
    fn png_sizes_are_read_from_the_header() {
        assert_eq!(png_size(&square_png(30, [0, 0, 0, 255])), Some((30, 30)));
        assert_eq!(png_size(b"GIF89a not a png at all"), None);
        assert_eq!(png_size(&[]), None);
    }

    #[tokio::test]
    async fn found_icons_are_stored_and_missing_ones_are_remembered() {
        let wiki = FakeWiki {
            files: HashMap::from([
                (
                    "File:Bandos hilt.png".to_string(),
                    square_png(30, [255, 0, 0, 255]),
                ),
                ("File:Broken.png".to_string(), b"<html>".to_vec()),
            ]),
            ..FakeWiki::default()
        };
        let store = MemoryStore::default();
        let now = at("2027-01-30T00:00:00Z");
        let names = ["Bandos hilt", "Zuk cape", "Broken"].map(str::to_string);

        let report = fetch(&wiki, &store, &names, now).await;

        assert_eq!(
            report,
            FetchReport {
                fetched: 1,
                missing: 1,
                failed: 1
            }
        );
        let hilt = store.load("Bandos hilt").unwrap();
        assert_eq!(
            image_of(&hilt).map(|icon| (icon.width, icon.height)),
            Some((30, 30))
        );
        assert_eq!(store.load("Zuk cape").unwrap().png, None);
        assert_eq!(store.load("Broken"), None);
    }

    #[tokio::test]
    async fn lookups_are_batched_by_fifty() {
        let wiki = FakeWiki::default();
        let names: Vec<String> = (0..120).map(|index| format!("Item {index}")).collect();

        fetch(
            &wiki,
            &MemoryStore::default(),
            &names,
            at("2027-01-30T00:00:00Z"),
        )
        .await;

        assert_eq!(*wiki.lookups.lock().unwrap(), [50, 50, 20]);
    }

    #[tokio::test]
    async fn a_failed_lookup_keeps_the_cached_icon() {
        let wiki = FakeWiki {
            fail_lookups: true,
            ..FakeWiki::default()
        };
        let store = MemoryStore::default();
        let old = Entry {
            png: Some(square_png(30, [0, 0, 0, 255])),
            checked_at: at("2026-12-01T00:00:00Z"),
        };
        store.save("Bandos hilt", &old).unwrap();

        let report = fetch(
            &wiki,
            &store,
            &["Bandos hilt".to_string()],
            at("2027-01-30T00:00:00Z"),
        )
        .await;

        assert_eq!(report.failed, 1);
        assert_eq!(store.load("Bandos hilt"), Some(old));
    }
}
