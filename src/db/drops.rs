use anyhow::{Context, Result};
use sqlx::PgPool;

use crate::db::bingos::{self, CountingWindow};
use crate::db::items;
use crate::runescape::events::{DropEvent, PlayerEvent};

/// What happened when a drop was offered to [`record`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RecordOutcome {
    /// The drop was new and has been stored.
    Recorded,
    /// The same drop was already stored, so nothing changed.
    Duplicate,
    /// The drop happened before the bingo started or the participant signed up, or after the
    /// bingo ended, so it does not count.
    OutsideWindow,
}

/// Counts the drops recorded for a participant.
///
/// # Errors
/// Returns an error if the query fails.
pub async fn count_for_participant(pool: &PgPool, participant_id: i64) -> Result<i64> {
    sqlx::query_scalar("SELECT COUNT(*) FROM pvm_bingo.player_drops WHERE participant_id = $1")
        .bind(participant_id)
        .fetch_one(pool)
        .await
        .with_context(|| format!("failed to count the drops of participant {participant_id}"))
}

/// Records one drop for a participant if it happened while it could count for them.
///
/// A drop counts only if its `occurred_at` is no earlier than the later of the bingo's start and
/// the participant's signup, and no later than the bingo's end, boundaries included. The check
/// uses the time in the log, not the time we noticed the drop, so a drop from just before the
/// end still counts when it is polled afterwards. A drop outside the window is not stored and
/// does not create an item.
///
/// Safe to call repeatedly with the same drop: a drop is identified by participant, item and
/// `occurred_at`, and a duplicate is reported as [`RecordOutcome::Duplicate`].
///
/// # Errors
/// Returns an error if `participant_id` does not exist, the item cannot be resolved, or a query
/// fails.
pub async fn record(
    pool: &PgPool,
    participant_id: i64,
    drop_event: &DropEvent,
) -> Result<RecordOutcome> {
    let window = bingos::window_for_participant(pool, participant_id).await?;
    record_within(pool, participant_id, &window, drop_event).await
}

/// Records a drop for a participant whose bingo window is already known.
///
/// Split out of [`record`] so a batch can look the window up once instead of once per drop.
async fn record_within(
    pool: &PgPool,
    participant_id: i64,
    window: &CountingWindow,
    drop_event: &DropEvent,
) -> Result<RecordOutcome> {
    if !window.contains(drop_event.occurred_at) {
        return Ok(RecordOutcome::OutsideWindow);
    }

    let item_id = items::get_or_create(pool, &drop_event.item_name).await?;

    let result = sqlx::query(
        "INSERT INTO pvm_bingo.player_drops (participant_id, item_id, occurred_at)
         VALUES ($1, $2, $3)
         ON CONFLICT DO NOTHING",
    )
    .bind(participant_id)
    .bind(item_id)
    .bind(drop_event.occurred_at)
    .execute(pool)
    .await
    .with_context(|| {
        format!(
            "failed to record drop {:?} for participant {participant_id}",
            drop_event.item_name
        )
    })?;

    Ok(if result.rows_affected() > 0 {
        RecordOutcome::Recorded
    } else {
        RecordOutcome::Duplicate
    })
}

/// Records every drop found in a batch of raw events for a participant.
///
/// Events that are not drops are skipped, and so are drops outside the participant's counting
/// window. Returns
/// how many drops were newly recorded, which is zero when the same events are polled again.
///
/// # Errors
/// Returns an error if the participant does not exist. Otherwise stops at the first error from
/// recording a drop; drops recorded before it stay recorded.
pub async fn record_events(
    pool: &PgPool,
    participant_id: i64,
    events: &[PlayerEvent],
) -> Result<usize> {
    let window = bingos::window_for_participant(pool, participant_id).await?;

    let mut recorded = 0;
    for drop_event in events.iter().filter_map(PlayerEvent::as_drop) {
        let outcome = record_within(pool, participant_id, &window, &drop_event).await?;
        if outcome == RecordOutcome::Recorded {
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

    async fn bingo(pool: &PgPool, name: &str, starts_at: &str, ends_at: &str) -> i64 {
        sqlx::query_scalar(
            "INSERT INTO pvm_bingo.bingos (name, guild_id, starts_at, ends_at, board_rows, board_columns)
             VALUES ($1, 1, $2::timestamptz, $3::timestamptz, 3, 3)
             ON CONFLICT (guild_id, (LOWER(name))) DO UPDATE SET name = pvm_bingo.bingos.name
             RETURNING id",
        )
        .bind(name)
        .bind(starts_at)
        .bind(ends_at)
        .fetch_one(pool)
        .await
        .unwrap()
    }

    async fn participant_signed_up_at(
        pool: &PgPool,
        bingo_id: i64,
        discord_id: i64,
        signed_up: &str,
    ) -> i64 {
        sqlx::query_scalar(
            "INSERT INTO pvm_bingo.bingo_participants (discord_id, bingo_id, created_at)
             VALUES ($1, $2, $3::timestamptz) RETURNING id",
        )
        .bind(discord_id)
        .bind(bingo_id)
        .bind(signed_up)
        .fetch_one(pool)
        .await
        .unwrap()
    }

    async fn participant_in(pool: &PgPool, bingo_id: i64, discord_id: i64) -> i64 {
        participant_signed_up_at(pool, bingo_id, discord_id, "2026-11-01T00:00:00Z").await
    }

    async fn participant(pool: &PgPool, discord_id: i64) -> i64 {
        let bingo_id = bingo(
            pool,
            "Test Bingo",
            "2026-12-01T00:00:00Z",
            "2026-12-08T00:00:00Z",
        )
        .await;
        participant_in(pool, bingo_id, discord_id).await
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

    async fn item_count(pool: &PgPool) -> i64 {
        sqlx::query_scalar("SELECT count(*) FROM pvm_bingo.items")
            .fetch_one(pool)
            .await
            .unwrap()
    }

    #[sqlx::test]
    async fn records_a_new_drop(pool: PgPool) {
        let id = participant(&pool, 1).await;

        let outcome = record(&pool, id, &drop_of("Glacor core", "2026-12-02T13:36:38Z"))
            .await
            .unwrap();

        assert_eq!(outcome, RecordOutcome::Recorded);
        assert_eq!(drop_count(&pool).await, 1);
    }

    #[sqlx::test]
    async fn recording_the_same_drop_twice_is_a_duplicate(pool: PgPool) {
        let id = participant(&pool, 1).await;
        let found = drop_of("Glacor core", "2026-12-02T13:36:38Z");

        assert_eq!(
            record(&pool, id, &found).await.unwrap(),
            RecordOutcome::Recorded
        );
        assert_eq!(
            record(&pool, id, &found).await.unwrap(),
            RecordOutcome::Duplicate
        );
        assert_eq!(drop_count(&pool).await, 1);
    }

    #[sqlx::test]
    async fn the_same_item_at_another_time_is_a_separate_drop(pool: PgPool) {
        let id = participant(&pool, 1).await;

        let first = record(&pool, id, &drop_of("dragon mask", "2026-12-02T13:36:38Z"))
            .await
            .unwrap();
        let second = record(&pool, id, &drop_of("dragon mask", "2026-12-02T13:36:39Z"))
            .await
            .unwrap();

        assert_eq!(first, RecordOutcome::Recorded);
        assert_eq!(second, RecordOutcome::Recorded);
        assert_eq!(drop_count(&pool).await, 2);
    }

    #[sqlx::test]
    async fn two_participants_can_record_the_same_drop(pool: PgPool) {
        let first = participant(&pool, 1).await;
        let second = participant(&pool, 2).await;
        let found = drop_of("Glacor core", "2026-12-02T13:36:38Z");

        assert_eq!(
            record(&pool, first, &found).await.unwrap(),
            RecordOutcome::Recorded
        );
        assert_eq!(
            record(&pool, second, &found).await.unwrap(),
            RecordOutcome::Recorded
        );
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

        assert_eq!(item_count(&pool).await, 1);
    }

    #[sqlx::test]
    async fn an_unknown_participant_is_an_error(pool: PgPool) {
        let result = record(&pool, 999, &drop_of("Glacor core", "2026-12-02T13:36:38Z")).await;

        assert!(result.is_err());
        assert_eq!(drop_count(&pool).await, 0);
    }

    #[sqlx::test]
    async fn a_drop_before_the_bingo_starts_is_not_recorded(pool: PgPool) {
        let id = participant(&pool, 1).await;

        let outcome = record(&pool, id, &drop_of("Glacor core", "2026-11-30T23:59:59Z"))
            .await
            .unwrap();

        assert_eq!(outcome, RecordOutcome::OutsideWindow);
        assert_eq!(drop_count(&pool).await, 0);
    }

    #[sqlx::test]
    async fn a_drop_after_the_bingo_ends_is_not_recorded(pool: PgPool) {
        let id = participant(&pool, 1).await;

        let outcome = record(&pool, id, &drop_of("Glacor core", "2026-12-08T00:00:01Z"))
            .await
            .unwrap();

        assert_eq!(outcome, RecordOutcome::OutsideWindow);
        assert_eq!(drop_count(&pool).await, 0);
    }

    #[sqlx::test]
    async fn a_drop_outside_the_window_does_not_create_an_item(pool: PgPool) {
        let id = participant(&pool, 1).await;

        record(&pool, id, &drop_of("Glacor core", "2026-12-09T00:00:00Z"))
            .await
            .unwrap();

        assert_eq!(item_count(&pool).await, 0);
    }

    #[sqlx::test]
    async fn drops_exactly_at_the_start_and_end_count(pool: PgPool) {
        let id = participant(&pool, 1).await;

        let at_start = record(&pool, id, &drop_of("Glacor core", "2026-12-01T00:00:00Z"))
            .await
            .unwrap();
        let at_end = record(&pool, id, &drop_of("Zamorak hilt", "2026-12-08T00:00:00Z"))
            .await
            .unwrap();

        assert_eq!(at_start, RecordOutcome::Recorded);
        assert_eq!(at_end, RecordOutcome::Recorded);
    }

    #[sqlx::test]
    async fn a_drop_before_the_participant_signed_up_is_not_recorded(pool: PgPool) {
        let bingo_id = bingo(
            &pool,
            "Test Bingo",
            "2026-12-01T00:00:00Z",
            "2026-12-08T00:00:00Z",
        )
        .await;
        let id = participant_signed_up_at(&pool, bingo_id, 1, "2026-12-04T12:00:00Z").await;

        let before = record(&pool, id, &drop_of("Glacor core", "2026-12-03T10:00:00Z"))
            .await
            .unwrap();

        assert_eq!(before, RecordOutcome::OutsideWindow);
        assert_eq!(drop_count(&pool).await, 0);
        assert_eq!(item_count(&pool).await, 0);
    }

    #[sqlx::test]
    async fn drops_at_or_after_signup_count(pool: PgPool) {
        let bingo_id = bingo(
            &pool,
            "Test Bingo",
            "2026-12-01T00:00:00Z",
            "2026-12-08T00:00:00Z",
        )
        .await;
        let id = participant_signed_up_at(&pool, bingo_id, 1, "2026-12-04T12:00:00Z").await;

        let at_signup = record(&pool, id, &drop_of("Glacor core", "2026-12-04T12:00:00Z"))
            .await
            .unwrap();
        let after = record(&pool, id, &drop_of("Zamorak hilt", "2026-12-04T12:00:01Z"))
            .await
            .unwrap();

        assert_eq!(at_signup, RecordOutcome::Recorded);
        assert_eq!(after, RecordOutcome::Recorded);
    }

    #[sqlx::test]
    async fn signing_up_before_the_bingo_starts_does_not_count_earlier_drops(pool: PgPool) {
        let bingo_id = bingo(
            &pool,
            "Test Bingo",
            "2026-12-01T00:00:00Z",
            "2026-12-08T00:00:00Z",
        )
        .await;
        let id = participant_signed_up_at(&pool, bingo_id, 1, "2026-11-20T09:00:00Z").await;

        let between = record(&pool, id, &drop_of("Glacor core", "2026-11-25T00:00:00Z"))
            .await
            .unwrap();

        assert_eq!(between, RecordOutcome::OutsideWindow);
    }

    #[sqlx::test]
    async fn a_late_signup_with_old_events_only_counts_the_newer_ones(pool: PgPool) {
        let bingo_id = bingo(
            &pool,
            "Test Bingo",
            "2026-12-01T00:00:00Z",
            "2026-12-08T00:00:00Z",
        )
        .await;
        let id = participant_signed_up_at(&pool, bingo_id, 1, "2026-12-04T12:00:00Z").await;
        let events = vec![
            drop_event("Newest", "2026-12-05T08:00:00Z"),
            drop_event("Newer", "2026-12-04T13:00:00Z"),
            drop_event("Older", "2026-12-03T09:00:00Z"),
            drop_event("Oldest", "2026-12-02T09:00:00Z"),
        ];

        assert_eq!(record_events(&pool, id, &events).await.unwrap(), 2);
        assert_eq!(item_count(&pool).await, 2);
    }

    #[sqlx::test]
    async fn each_participant_is_judged_by_their_own_bingos_window(pool: PgPool) {
        let early = bingo(
            &pool,
            "Early",
            "2026-12-01T00:00:00Z",
            "2026-12-08T00:00:00Z",
        )
        .await;
        let late = bingo(
            &pool,
            "Late",
            "2026-12-10T00:00:00Z",
            "2026-12-17T00:00:00Z",
        )
        .await;
        let in_early = participant_in(&pool, early, 1).await;
        let in_late = participant_in(&pool, late, 1).await;
        let found = drop_of("Glacor core", "2026-12-12T12:00:00Z");

        assert_eq!(
            record(&pool, in_early, &found).await.unwrap(),
            RecordOutcome::OutsideWindow
        );
        assert_eq!(
            record(&pool, in_late, &found).await.unwrap(),
            RecordOutcome::Recorded
        );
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
    async fn record_events_only_counts_drops_inside_the_window(pool: PgPool) {
        let id = participant(&pool, 1).await;
        let events = vec![
            drop_event("Late find", "2026-12-08T00:00:01Z"),
            drop_event("Glacor core", "2026-12-02T13:36:38Z"),
            drop_event("Zamorak hilt", "2026-12-02T14:00:00Z"),
            drop_event("Old find", "2026-11-20T10:00:00Z"),
        ];

        assert_eq!(record_events(&pool, id, &events).await.unwrap(), 2);
        assert_eq!(drop_count(&pool).await, 2);
        assert_eq!(item_count(&pool).await, 2);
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

    #[sqlx::test]
    async fn record_events_for_an_unknown_participant_is_an_error(pool: PgPool) {
        let events = vec![drop_event("Glacor core", "2026-12-02T13:36:38Z")];

        assert!(record_events(&pool, 999, &events).await.is_err());
    }
    async fn removed_at(pool: &PgPool, participant_id: i64, moment: &str) {
        sqlx::query(
            "UPDATE pvm_bingo.bingo_participants
             SET removed_at = $2::timestamptz, removed_by = 99 WHERE id = $1",
        )
        .bind(participant_id)
        .bind(moment)
        .execute(pool)
        .await
        .unwrap();
    }

    #[sqlx::test]
    async fn drops_before_a_removal_count_and_drops_after_it_do_not(pool: PgPool) {
        let id = participant(&pool, 1).await;
        removed_at(&pool, id, "2026-12-04T00:00:00Z").await;

        let before = record(&pool, id, &drop_of("Glacor core", "2026-12-03T00:00:00Z"))
            .await
            .unwrap();
        let after = record(&pool, id, &drop_of("Zamorak hilt", "2026-12-05T00:00:00Z"))
            .await
            .unwrap();

        assert_eq!(before, RecordOutcome::Recorded);
        assert_eq!(after, RecordOutcome::OutsideWindow);
        assert_eq!(drop_count(&pool).await, 1);
        assert_eq!(item_count(&pool).await, 1);
    }

    #[sqlx::test]
    async fn a_drop_at_the_exact_moment_of_removal_still_counts(pool: PgPool) {
        let id = participant(&pool, 1).await;
        removed_at(&pool, id, "2026-12-04T00:00:00Z").await;

        let outcome = record(&pool, id, &drop_of("Glacor core", "2026-12-04T00:00:00Z"))
            .await
            .unwrap();

        assert_eq!(outcome, RecordOutcome::Recorded);
    }

    #[sqlx::test]
    async fn a_batch_for_a_removed_participant_records_only_what_came_before(pool: PgPool) {
        let id = participant(&pool, 1).await;
        removed_at(&pool, id, "2026-12-04T00:00:00Z").await;

        let recorded = record_events(
            &pool,
            id,
            &[
                drop_event("Glacor core", "2026-12-02T00:00:00Z"),
                drop_event("Zamorak hilt", "2026-12-03T12:00:00Z"),
                drop_event("Bandos hilt", "2026-12-06T00:00:00Z"),
            ],
        )
        .await
        .unwrap();

        assert_eq!(recorded, 2);
    }

    #[sqlx::test]
    async fn counting_drops_for_a_participant_ignores_other_participants(pool: PgPool) {
        let bingo_id = bingo(
            &pool,
            "Test Bingo",
            "2026-12-01T00:00:00Z",
            "2026-12-08T00:00:00Z",
        )
        .await;
        let first = participant_in(&pool, bingo_id, 1).await;
        let second = participant_in(&pool, bingo_id, 2).await;
        record(
            &pool,
            first,
            &drop_of("Glacor core", "2026-12-02T00:00:00Z"),
        )
        .await
        .unwrap();
        record(
            &pool,
            first,
            &drop_of("Zamorak hilt", "2026-12-03T00:00:00Z"),
        )
        .await
        .unwrap();
        record(
            &pool,
            second,
            &drop_of("Glacor core", "2026-12-02T00:00:00Z"),
        )
        .await
        .unwrap();

        assert_eq!(count_for_participant(&pool, first).await.unwrap(), 2);
        assert_eq!(count_for_participant(&pool, second).await.unwrap(), 1);
    }
    #[sqlx::test]
    async fn after_a_restore_counting_resumes_from_the_restore_and_skips_the_gap(pool: PgPool) {
        let id = participant(&pool, 1).await;
        sqlx::query(
            "UPDATE pvm_bingo.bingo_participants
             SET removed_at = NULL, removed_by = NULL,
                 rejoined_at = '2026-12-06T00:00:00Z'
             WHERE id = $1",
        )
        .bind(id)
        .execute(&pool)
        .await
        .unwrap();

        let before_removal = record(&pool, id, &drop_of("Glacor core", "2026-12-03T00:00:00Z"))
            .await
            .unwrap();
        let during_the_gap = record(&pool, id, &drop_of("Zamorak hilt", "2026-12-05T00:00:00Z"))
            .await
            .unwrap();
        let after_restore = record(&pool, id, &drop_of("Bandos hilt", "2026-12-07T00:00:00Z"))
            .await
            .unwrap();

        assert_eq!(before_removal, RecordOutcome::OutsideWindow);
        assert_eq!(during_the_gap, RecordOutcome::OutsideWindow);
        assert_eq!(after_restore, RecordOutcome::Recorded);
    }
}
