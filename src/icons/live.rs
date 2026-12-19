use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use anyhow::Result;
use chrono::Utc;
use sqlx::PgPool;

use crate::db::catalog;
use crate::icons::store::DiskIconStore;
use crate::icons::{
    Entry, FetchReport, IconImage, IconSource, IconStore, fetch, image_of, needs_fetch,
};
use crate::wiki::WikiClient;

/// How often every stored item's icon is checked for refreshing.
const WARM_EVERY: Duration = Duration::from_secs(24 * 60 * 60);

impl IconSource for WikiClient {
    async fn image_urls(&self, titles: &[String]) -> Result<HashMap<String, Option<String>>> {
        WikiClient::image_urls(self, titles).await
    }

    async fn download(&self, url: &str) -> Result<Vec<u8>> {
        WikiClient::download(self, url).await
    }
}

/// Item icons from the RuneScape Wiki, cached on disk.
///
/// Fetching runs one round at a time, so two boards needing the same icons never ask the wiki
/// twice. Renders never fetch themselves: they ask for icons, wait a few seconds for any that are
/// missing or due, and draw a placeholder for anything still not there.
pub struct IconService {
    wiki: WikiClient,
    store: DiskIconStore,
    fetching: tokio::sync::Mutex<()>,
}

impl IconService {
    /// Opens the icon cache in `cache_dir`.
    ///
    /// # Errors
    /// Returns an error if the cache directory cannot be created or the wiki client cannot be
    /// built.
    pub fn open(cache_dir: &Path) -> Result<Arc<Self>> {
        Ok(Arc::new(Self {
            wiki: WikiClient::new()?,
            store: DiskIconStore::open(cache_dir)?,
            fetching: tokio::sync::Mutex::new(()),
        }))
    }

    /// The cached icons for `names`, after waiting up to `wait` for any that need fetching.
    ///
    /// A fetch that takes longer carries on in the background, so the next picture has them.
    /// An icon due for refreshing is still returned while it is refreshed.
    pub async fn icons(
        self: &Arc<Self>,
        names: &[String],
        wait: Duration,
    ) -> HashMap<String, IconImage> {
        let now = Utc::now();
        let due: Vec<String> = names
            .iter()
            .filter(|name| needs_fetch(self.store.load(name).as_ref(), now))
            .cloned()
            .collect();
        if !due.is_empty() {
            let service = Arc::clone(self);
            let task = tokio::spawn(async move { service.refresh(due).await });
            let _ = tokio::time::timeout(wait, task).await;
        }
        names
            .iter()
            .filter_map(|name| {
                let icon = self.store.load(name).as_ref().and_then(image_of)?;
                Some((name.clone(), icon))
            })
            .collect()
    }

    /// Which of `names` the wiki was asked about and had no image for.
    pub fn missing(&self, names: &[String]) -> Vec<String> {
        names
            .iter()
            .filter(|name| matches!(self.store.load(name), Some(Entry { png: None, .. })))
            .cloned()
            .collect()
    }

    /// The closest PNG file on the wiki to a name that has no icon of its own, to suggest to the
    /// admin: a file whose name starts with it, such as a variant like `Name (gold)`, else the best
    /// full-text match. `None` if both searches find nothing or fail.
    pub async fn suggest(&self, name: &str) -> Option<String> {
        for prefix in [true, false] {
            match self.wiki.search_png_files(name, 1, prefix).await {
                Ok(found) => {
                    if let Some(first) = found.into_iter().next() {
                        return Some(first);
                    }
                }
                Err(error) => tracing::warn!(%error, name, "wiki file search failed"),
            }
        }
        None
    }

    /// Fetches whichever of `names` are due, one round at a time.
    pub async fn refresh(&self, names: Vec<String>) -> FetchReport {
        let _round = self.fetching.lock().await;
        let now = Utc::now();
        let due: Vec<String> = names
            .into_iter()
            .filter(|name| needs_fetch(self.store.load(name).as_ref(), now))
            .collect();
        if due.is_empty() {
            return FetchReport::default();
        }
        fetch(&self.wiki, &self.store, &due, now).await
    }
}

/// Keeps every stored item's icon cached: checks them all at startup, then once a day, and
/// fetches those never fetched, missing for a while, or older than the refresh age.
pub async fn keep_warm(service: Arc<IconService>, pool: PgPool) {
    loop {
        match catalog::load(&pool).await {
            Ok(catalog) => {
                let names = catalog.items.into_iter().map(|item| item.name).collect();
                let report = service.refresh(names).await;
                if report != FetchReport::default() {
                    tracing::info!(
                        fetched = report.fetched,
                        missing = report.missing,
                        failed = report.failed,
                        "refreshed item icons"
                    );
                }
            }
            Err(error) => tracing::warn!(%error, "failed to list items for icon refreshing"),
        }
        tokio::time::sleep(WARM_EVERY).await;
    }
}
