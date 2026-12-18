use std::collections::HashMap;

use anyhow::Result;
use chrono::{DateTime, Duration, Utc};
use sqlx::PgPool;

use crate::db::drops::{self, NewDrop, PollTarget};
use crate::db::items;
use crate::poller::{EventSource, FetchError, Fetched, KEEP_AFTER_END, PollStore};
use crate::runescape::{RateLimited, RunescapeClient};

/// The poller's store backed by Postgres. Each method is one query in `crate::db`.
pub struct PgPollStore {
    pub pool: PgPool,
}

impl PollStore for PgPollStore {
    async fn targets(&self, now: DateTime<Utc>) -> Result<Vec<PollTarget>> {
        drops::poll_targets(&self.pool, now, KEEP_AFTER_END).await
    }

    async fn item_ids(&self, names: &[String]) -> Result<HashMap<String, i64>> {
        items::ids_by_name(&self.pool, names).await
    }

    async fn insert_drops(&self, new_drops: &[NewDrop]) -> Result<u64> {
        drops::insert(&self.pool, new_drops).await
    }
}

/// The poller's event source backed by the Adventurer's Log API.
pub struct ApiEventSource {
    pub client: RunescapeClient,
}

impl EventSource for ApiEventSource {
    async fn fetch(&self, name: &str) -> Result<Fetched, FetchError> {
        match self.client.player_events(name).await {
            Ok(Some(response)) => Ok(Fetched::Events(response.events)),
            Ok(None) => Ok(Fetched::NotFound),
            Err(error) => Err(match error.downcast_ref::<RateLimited>() {
                Some(limited) => FetchError::RateLimited(
                    limited
                        .retry_after
                        .and_then(|wait| Duration::from_std(wait).ok()),
                ),
                None => FetchError::Failed(error),
            }),
        }
    }
}
