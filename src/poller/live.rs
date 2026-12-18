use std::collections::HashMap;

use anyhow::Result;
use chrono::{DateTime, Duration, Utc};
use sqlx::PgPool;

use crate::db::drops::{self, NewDrop, PollTarget};
use crate::db::{bingos, claims, items, rulesets, scoring as score_data};
use crate::poller::{EventSource, FetchError, Fetched, KEEP_AFTER_END, PollStore};
use crate::runescape::{RateLimited, RunescapeClient};
use crate::scoring::claims::{FINALIZE_AFTER_END, settle};
use crate::scoring::rulesets::RulesetKind;

/// How far back the startup sweep looks for ended bingos whose banked drops were never claimed.
const FINALIZE_LOOKBACK: Duration = Duration::days(7);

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

    async fn settle_claims(&self, bingo_id: i64, finalize: bool) -> Result<u64> {
        let Some(bingo) = bingos::find_by_id(&self.pool, bingo_id).await? else {
            return Ok(0);
        };
        let input = score_data::load(&self.pool, &bingo).await?;
        let made: Vec<(i64, i64)> = settle(&input, finalize)
            .into_iter()
            .map(|claim| (claim.drop_id, claim.tile_id))
            .collect();
        claims::insert(&self.pool, &made, None).await
    }

    async fn bingos_to_finalize(&self, now: DateTime<Utc>) -> Result<Vec<i64>> {
        rulesets::bingos_ended_with(
            &self.pool,
            RulesetKind::DropCountedOnlyOnce,
            now - FINALIZE_LOOKBACK,
            now - FINALIZE_AFTER_END,
        )
        .await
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
