use anyhow::{Context, Result};
use sqlx::PgPool;

/// The result of removing a participant from a bingo.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RemoveOutcome {
    /// False when the participant had already been removed before this call.
    pub newly_removed: bool,
    /// How many recorded drops were deleted, which is zero unless deletion was requested.
    pub drops_deleted: u64,
}

/// The result of restoring a removed participant.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RestoreOutcome {
    /// They are active again. `name_cleared` is true when their RuneScape name was linked by
    /// someone else while they were removed, so it had to be unlinked.
    Restored { name_cleared: bool },
    /// They were not removed, so nothing changed.
    NotRemoved,
}

/// Removes a participant from a bingo, optionally deleting the drops recorded for them.
///
/// The participant's row is kept and marked removed, with who did it and when. From that moment
/// their counting window ends, so drops that happen later are never recorded, and the poller
/// is expected to skip them. Drops recorded before then are left alone unless `delete_drops` is
/// true, in which case they are deleted for good. Their RuneScape name becomes free for someone
/// else in the same bingo to link.
///
/// Removing someone who is already removed keeps the original removal time, but still deletes
/// their drops if `delete_drops` is true, so an admin can follow up later.
///
/// # Errors
/// Returns an error if the participant does not exist or a query fails.
pub async fn remove(
    pool: &PgPool,
    participant_id: i64,
    removed_by: i64,
    delete_drops: bool,
) -> Result<RemoveOutcome> {
    let mut transaction = pool
        .begin()
        .await
        .context("failed to start a transaction")?;

    let was_removed: Option<bool> = sqlx::query_scalar(
        "SELECT removed_at IS NOT NULL FROM pvm_bingo.bingo_participants
         WHERE id = $1 FOR UPDATE",
    )
    .bind(participant_id)
    .fetch_optional(&mut *transaction)
    .await
    .with_context(|| format!("failed to look up participant {participant_id}"))?;
    let was_removed =
        was_removed.with_context(|| format!("participant {participant_id} does not exist"))?;

    if !was_removed {
        sqlx::query(
            "UPDATE pvm_bingo.bingo_participants
             SET removed_at = NOW(), removed_by = $2
             WHERE id = $1",
        )
        .bind(participant_id)
        .bind(removed_by)
        .execute(&mut *transaction)
        .await
        .with_context(|| format!("failed to remove participant {participant_id}"))?;
    }

    let drops_deleted = if delete_drops {
        sqlx::query("DELETE FROM pvm_bingo.player_drops WHERE participant_id = $1")
            .bind(participant_id)
            .execute(&mut *transaction)
            .await
            .with_context(|| format!("failed to delete the drops of participant {participant_id}"))?
            .rows_affected()
    } else {
        0
    };

    transaction
        .commit()
        .await
        .context("failed to commit the removal")?;

    Ok(RemoveOutcome {
        newly_removed: !was_removed,
        drops_deleted,
    })
}

/// Lets a removed participant take part again.
///
/// Their counting window restarts at this moment, so drops from the time they were removed are
/// not counted, and drops recorded before the removal are left as they were. Their payment
/// record is kept. If someone else linked their RuneScape name while they were removed, the name
/// is unlinked from them and [`RestoreOutcome::Restored`] says so, since a name can belong to
/// only one active participant in a bingo.
///
/// Restoring someone who is not removed changes nothing.
///
/// # Errors
/// Returns an error if the participant does not exist or a query fails.
pub async fn restore(pool: &PgPool, participant_id: i64) -> Result<RestoreOutcome> {
    let mut transaction = pool
        .begin()
        .await
        .context("failed to start a transaction")?;

    let current: Option<(bool, Option<String>, i64)> = sqlx::query_as(
        "SELECT removed_at IS NOT NULL, runescape_name, bingo_id
         FROM pvm_bingo.bingo_participants WHERE id = $1 FOR UPDATE",
    )
    .bind(participant_id)
    .fetch_optional(&mut *transaction)
    .await
    .with_context(|| format!("failed to look up participant {participant_id}"))?;
    let (was_removed, name, bingo_id) =
        current.with_context(|| format!("participant {participant_id} does not exist"))?;

    if !was_removed {
        return Ok(RestoreOutcome::NotRemoved);
    }

    let name_taken = match &name {
        Some(name) => sqlx::query_scalar::<_, bool>(
            "SELECT EXISTS (
                 SELECT 1 FROM pvm_bingo.bingo_participants
                 WHERE bingo_id = $1 AND id <> $2 AND removed_at IS NULL
                   AND LOWER(runescape_name) = LOWER($3))",
        )
        .bind(bingo_id)
        .bind(participant_id)
        .bind(name)
        .fetch_one(&mut *transaction)
        .await
        .with_context(|| format!("failed to check the name of participant {participant_id}"))?,
        None => false,
    };

    sqlx::query(
        "UPDATE pvm_bingo.bingo_participants
         SET removed_at = NULL, removed_by = NULL, rejoined_at = NOW(),
             runescape_name = CASE WHEN $2 THEN NULL ELSE runescape_name END
         WHERE id = $1",
    )
    .bind(participant_id)
    .bind(name_taken)
    .execute(&mut *transaction)
    .await
    .with_context(|| format!("failed to restore participant {participant_id}"))?;

    transaction
        .commit()
        .await
        .context("failed to commit the restore")?;

    Ok(RestoreOutcome::Restored {
        name_cleared: name_taken,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::participants::linking::*;
    use crate::db::participants::payment::*;
    use crate::db::participants::*;
    use crate::test_support::{insert_bingo, join_player};

    async fn insert_drop(pool: &PgPool, participant_id: i64, item: &str, at: &str) {
        let item_id: i64 = sqlx::query_scalar(
            "INSERT INTO pvm_bingo.items (name) VALUES ($1)
             ON CONFLICT ((LOWER(name))) DO UPDATE SET name = pvm_bingo.items.name
             RETURNING id",
        )
        .bind(item)
        .fetch_one(pool)
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO pvm_bingo.player_drops (participant_id, item_id, occurred_at)
             VALUES ($1, $2, $3::timestamptz)",
        )
        .bind(participant_id)
        .bind(item_id)
        .bind(at)
        .execute(pool)
        .await
        .unwrap();
    }

    async fn drops_of(pool: &PgPool, participant_id: i64) -> i64 {
        sqlx::query_scalar("SELECT COUNT(*) FROM pvm_bingo.player_drops WHERE participant_id = $1")
            .bind(participant_id)
            .fetch_one(pool)
            .await
            .unwrap()
    }

    #[sqlx::test]
    async fn removing_marks_the_participant_with_who_and_when_and_keeps_the_row(pool: PgPool) {
        let bingo_id = insert_bingo(&pool, "Winter").await;
        let participant = join_player(&pool, bingo_id, 1).await;

        let outcome = remove(&pool, participant.id, 99, false).await.unwrap();

        assert_eq!(
            outcome,
            RemoveOutcome {
                newly_removed: true,
                drops_deleted: 0
            }
        );
        let stored = find(&pool, bingo_id, 1).await.unwrap().unwrap();
        assert!(stored.is_removed());
        assert_eq!(stored.removed_by, Some(99));
    }

    #[sqlx::test]
    async fn removing_without_the_flag_keeps_every_drop(pool: PgPool) {
        let bingo_id = insert_bingo(&pool, "Winter").await;
        let participant = join_player(&pool, bingo_id, 1).await;
        insert_drop(
            &pool,
            participant.id,
            "Example item",
            "2026-12-03T00:00:00Z",
        )
        .await;
        insert_drop(&pool, participant.id, "Other item", "2026-12-04T00:00:00Z").await;

        let outcome = remove(&pool, participant.id, 99, false).await.unwrap();

        assert_eq!(outcome.drops_deleted, 0);
        assert_eq!(drops_of(&pool, participant.id).await, 2);
    }

    #[sqlx::test]
    async fn removing_with_the_flag_deletes_only_that_participants_drops(pool: PgPool) {
        let bingo_id = insert_bingo(&pool, "Winter").await;
        let removed = join_player(&pool, bingo_id, 1).await;
        let other = join_player(&pool, bingo_id, 2).await;
        insert_drop(&pool, removed.id, "Example item", "2026-12-03T00:00:00Z").await;
        insert_drop(&pool, removed.id, "Other item", "2026-12-04T00:00:00Z").await;
        insert_drop(&pool, other.id, "Example item", "2026-12-03T00:00:00Z").await;

        let outcome = remove(&pool, removed.id, 99, true).await.unwrap();

        assert_eq!(
            outcome,
            RemoveOutcome {
                newly_removed: true,
                drops_deleted: 2
            }
        );
        assert_eq!(drops_of(&pool, removed.id).await, 0);
        assert_eq!(drops_of(&pool, other.id).await, 1);
        let items: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM pvm_bingo.items")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(items, 2);
    }

    #[sqlx::test]
    async fn removing_twice_keeps_the_first_removal_but_can_still_delete_drops(pool: PgPool) {
        let bingo_id = insert_bingo(&pool, "Winter").await;
        let participant = join_player(&pool, bingo_id, 1).await;
        insert_drop(
            &pool,
            participant.id,
            "Example item",
            "2026-12-03T00:00:00Z",
        )
        .await;
        remove(&pool, participant.id, 99, false).await.unwrap();
        let first = find(&pool, bingo_id, 1).await.unwrap().unwrap();

        let outcome = remove(&pool, participant.id, 100, true).await.unwrap();

        assert_eq!(
            outcome,
            RemoveOutcome {
                newly_removed: false,
                drops_deleted: 1
            }
        );
        let stored = find(&pool, bingo_id, 1).await.unwrap().unwrap();
        assert_eq!(
            (stored.removed_at, stored.removed_by),
            (first.removed_at, Some(99))
        );
    }

    #[sqlx::test]
    async fn removing_a_missing_participant_is_an_error(pool: PgPool) {
        assert!(remove(&pool, 999, 99, false).await.is_err());
    }

    #[sqlx::test]
    async fn the_database_rejects_half_a_removal_record(pool: PgPool) {
        let bingo_id = insert_bingo(&pool, "Winter").await;
        let participant = join_player(&pool, bingo_id, 1).await;

        let result =
            sqlx::query("UPDATE pvm_bingo.bingo_participants SET removed_at = NOW() WHERE id = $1")
                .bind(participant.id)
                .execute(&pool)
                .await;

        assert!(result.is_err());
    }

    #[sqlx::test]
    async fn restoring_a_removed_participant_makes_them_active_again(pool: PgPool) {
        let bingo_id = insert_bingo(&pool, "Winter").await;
        let participant = join_player(&pool, bingo_id, 1).await;
        remove(&pool, participant.id, 99, false).await.unwrap();

        let outcome = restore(&pool, participant.id).await.unwrap();

        assert_eq!(
            outcome,
            RestoreOutcome::Restored {
                name_cleared: false
            }
        );
        let stored = find(&pool, bingo_id, 1).await.unwrap().unwrap();
        assert!(!stored.is_removed());
        assert_eq!((stored.removed_at, stored.removed_by), (None, None));
        assert!(stored.rejoined_at.is_some());
    }

    #[sqlx::test]
    async fn restoring_keeps_drops_payment_and_a_free_name(pool: PgPool) {
        let bingo_id = insert_bingo(&pool, "Winter").await;
        let participant = join_player(&pool, bingo_id, 1).await;
        link_name(&pool, participant.id, "Test Player")
            .await
            .unwrap();
        mark_paid(&pool, participant.id, 99).await.unwrap();
        insert_drop(
            &pool,
            participant.id,
            "Example item",
            "2026-12-03T00:00:00Z",
        )
        .await;
        remove(&pool, participant.id, 99, false).await.unwrap();

        restore(&pool, participant.id).await.unwrap();

        let stored = find(&pool, bingo_id, 1).await.unwrap().unwrap();
        assert_eq!(stored.runescape_name.as_deref(), Some("Test Player"));
        assert!(stored.has_paid());
        assert_eq!(drops_of(&pool, participant.id).await, 1);
    }

    #[sqlx::test]
    async fn restoring_unlinks_a_name_that_someone_else_took_in_the_meantime(pool: PgPool) {
        let bingo_id = insert_bingo(&pool, "Winter").await;
        let first = join_player(&pool, bingo_id, 1).await;
        let second = join_player(&pool, bingo_id, 2).await;
        link_name(&pool, first.id, "Test Player").await.unwrap();
        remove(&pool, first.id, 99, false).await.unwrap();
        link_name(&pool, second.id, "test player").await.unwrap();

        let outcome = restore(&pool, first.id).await.unwrap();

        assert_eq!(outcome, RestoreOutcome::Restored { name_cleared: true });
        let restored = find(&pool, bingo_id, 1).await.unwrap().unwrap();
        let keeper = find(&pool, bingo_id, 2).await.unwrap().unwrap();
        assert_eq!(restored.runescape_name, None);
        assert_eq!(keeper.runescape_name.as_deref(), Some("test player"));
    }

    #[sqlx::test]
    async fn restoring_someone_who_is_not_removed_changes_nothing(pool: PgPool) {
        let bingo_id = insert_bingo(&pool, "Winter").await;
        let participant = join_player(&pool, bingo_id, 1).await;

        let outcome = restore(&pool, participant.id).await.unwrap();

        assert_eq!(outcome, RestoreOutcome::NotRemoved);
        let stored = find(&pool, bingo_id, 1).await.unwrap().unwrap();
        assert_eq!(stored.rejoined_at, None);
    }

    #[sqlx::test]
    async fn restoring_a_missing_participant_is_an_error(pool: PgPool) {
        assert!(restore(&pool, 999).await.is_err());
    }

    #[sqlx::test]
    async fn a_participant_can_be_removed_and_restored_more_than_once(pool: PgPool) {
        let bingo_id = insert_bingo(&pool, "Winter").await;
        let participant = join_player(&pool, bingo_id, 1).await;

        for _ in 0..2 {
            remove(&pool, participant.id, 99, false).await.unwrap();
            assert!(matches!(
                restore(&pool, participant.id).await.unwrap(),
                RestoreOutcome::Restored { .. }
            ));
        }

        assert!(
            !find(&pool, bingo_id, 1)
                .await
                .unwrap()
                .unwrap()
                .is_removed()
        );
    }
}
