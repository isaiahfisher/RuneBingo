use anyhow::{Context, Result};
use sqlx::PgPool;

use crate::db::items;
use crate::runescape::events::{DropEvent, PlayerEvent};

/// Records one drop for a participant, creating the item if needed.
///
/// Safe to call repeatedly with the same drop: a drop is identified by participant, item and
/// `occurred_at`, and a duplicate is ignored. Returns `true` if a new row was inserted and
/// `false` if the drop had already been recorded.
///
/// # Errors
/// Returns an error if the item cannot be resolved, if `participant_id` does not exist, or if
/// the query fails.
pub async fn record(pool: &PgPool, participant_id: i64, drop: &DropEvent) -> Result<bool> {
    let item_id = items::get_or_create(pool, &drop.item_name).await?;

    let result = sqlx::query(
        "INSERT INTO pvm_bingo.player_drops (participant_id, item_id, occurred_at)
         VALUES ($1, $2, $3)
         ON CONFLICT DO NOTHING",
    )
    .bind(participant_id)
    .bind(item_id)
    .bind(drop.occurred_at)
    .execute(pool)
    .await
    .with_context(|| {
        format!(
            "failed to record drop {:?} for participant {participant_id}",
            drop.item_name
        )
    })?;

    Ok(result.rows_affected() == 1)
}

/// Records every drop found in a batch of raw events for a participant.
///
/// Events that are not drops are skipped. Returns how many drops were newly recorded, which
/// is zero when the same events are polled again.
///
/// # Errors
/// Stops and returns the first error from [`record`]; drops recorded before it stay recorded.
pub async fn record_events(
    pool: &PgPool,
    participant_id: i64,
    events: &[PlayerEvent],
) -> Result<usize> {
    let mut recorded = 0;
    for drop in events.iter().filter_map(PlayerEvent::as_drop) {
        if record(pool, participant_id, &drop).await? {
            recorded += 1;
        }
    }
    Ok(recorded)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::runescape::events::{DropKind, ITEM_DROP_TYPE};
    use chrono::{DateTime, Utc};

    async fn test_bingo(pool: &PgPool) -> i64 {
        sqlx::query_scalar(
            "INSERT INTO pvm_bingo.bingos (name, guild_id, starts_at, ends_at)
             VALUES ('Test Bingo', 1, '2026-12-01T00:00:00Z', '2026-12-08T00:00:00Z')
             ON CONFLICT (guild_id, (LOWER(name))) DO UPDATE SET name = pvm_bingo.bingos.name
             RETURNING id",
        )
        .fetch_one(pool)
        .await
        .unwrap()
    }

    async fn participant(pool: &PgPool, discord_id: i64) -> i64 {
        let bingo_id = test_bingo(pool).await;

        sqlx::query_scalar(
            "INSERT INTO pvm_bingo.bingo_participants (discord_id, bingo_id)
             VALUES ($1, $2) RETURNING id",
        )
        .bind(discord_id)
        .bind(bingo_id)
        .fetch_one(pool)
        .await
        .unwrap()
    }

    fn at(timestamp: &str) -> DateTime<Utc> {
        timestamp.parse().unwrap()
    }

    fn drop_of(item: &str, timestamp: &str) -> DropEvent {
        DropEvent {
            kind: DropKind::Drop,
            occurred_at: at(timestamp),
            item_name: item.to_string(),
        }
    }

    fn drop_event(item: &str, timestamp: &str) -> PlayerEvent {
        PlayerEvent {
            event_type: ITEM_DROP_TYPE.to_string(),
            date: at(timestamp),
            text: format!("I found a {item}"),
            details: String::new(),
        }
    }

    async fn drop_count(pool: &PgPool) -> i64 {
        sqlx::query_scalar("SELECT count(*) FROM pvm_bingo.player_drops")
            .fetch_one(pool)
            .await
            .unwrap()
    }

    #[sqlx::test]
    async fn records_a_new_drop(pool: PgPool) {
        let id = participant(&pool, 1).await;

        let inserted = record(&pool, id, &drop_of("Glacor core", "2026-12-02T13:36:38Z"))
            .await
            .unwrap();

        assert!(inserted);
        assert_eq!(drop_count(&pool).await, 1);
    }

    #[sqlx::test]
    async fn recording_the_same_drop_twice_is_ignored(pool: PgPool) {
        let id = participant(&pool, 1).await;
        let drop = drop_of("Glacor core", "2026-12-02T13:36:38Z");

        assert!(record(&pool, id, &drop).await.unwrap());
        assert!(!record(&pool, id, &drop).await.unwrap());
        assert_eq!(drop_count(&pool).await, 1);
    }

    #[sqlx::test]
    async fn the_same_item_at_another_time_is_a_separate_drop(pool: PgPool) {
        let id = participant(&pool, 1).await;

        assert!(
            record(&pool, id, &drop_of("dragon mask", "2026-12-02T13:36:38Z"))
                .await
                .unwrap()
        );
        assert!(
            record(&pool, id, &drop_of("dragon mask", "2026-12-02T13:36:39Z"))
                .await
                .unwrap()
        );
        assert_eq!(drop_count(&pool).await, 2);
    }

    #[sqlx::test]
    async fn two_participants_can_record_the_same_drop(pool: PgPool) {
        let first = participant(&pool, 1).await;
        let second = participant(&pool, 2).await;
        let drop = drop_of("Glacor core", "2026-12-02T13:36:38Z");

        assert!(record(&pool, first, &drop).await.unwrap());
        assert!(record(&pool, second, &drop).await.unwrap());
    }

    #[sqlx::test]
    async fn spelling_variants_share_one_item_row(pool: PgPool) {
        let id = participant(&pool, 1).await;

        record(
            &pool,
            id,
            &drop_of("fleeting boots", "2026-12-02T13:36:38Z"),
        )
        .await
        .unwrap();
        record(
            &pool,
            id,
            &drop_of("Fleeting Boots", "2026-12-02T14:00:00Z"),
        )
        .await
        .unwrap();

        let items: i64 = sqlx::query_scalar("SELECT count(*) FROM pvm_bingo.items")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(items, 1);
    }

    #[sqlx::test]
    async fn an_unknown_participant_is_an_error(pool: PgPool) {
        let result = record(&pool, 999, &drop_of("Glacor core", "2026-12-02T13:36:38Z")).await;

        assert!(result.is_err());
        assert_eq!(drop_count(&pool).await, 0);
    }

    #[sqlx::test]
    async fn record_events_skips_non_drops_and_counts_new_ones(pool: PgPool) {
        let id = participant(&pool, 1).await;
        let kill_count = PlayerEvent {
            event_type: "rs_plog_npc_kill_count".to_string(),
            date: at("2026-12-02T13:36:38Z"),
            text: "I killed 6 Arch-Glacors.".to_string(),
            details: String::new(),
        };
        let events = vec![
            drop_event("Glacor core", "2026-12-02T13:36:38Z"),
            kill_count,
            drop_event("Zamorak hilt", "2026-12-02T14:00:00Z"),
        ];

        assert_eq!(record_events(&pool, id, &events).await.unwrap(), 2);
        assert_eq!(drop_count(&pool).await, 2);
    }

    #[sqlx::test]
    async fn polling_the_same_events_again_records_nothing(pool: PgPool) {
        let id = participant(&pool, 1).await;
        let events = vec![
            drop_event("Glacor core", "2026-12-02T13:36:38Z"),
            drop_event("Zamorak hilt", "2026-12-02T14:00:00Z"),
        ];

        assert_eq!(record_events(&pool, id, &events).await.unwrap(), 2);
        assert_eq!(record_events(&pool, id, &events).await.unwrap(), 0);
        assert_eq!(drop_count(&pool).await, 2);
    }
}
