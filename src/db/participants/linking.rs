use anyhow::{Context, Result};
use sqlx::PgPool;

/// The result of linking a RuneScape name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LinkOutcome {
    Linked,
    NameTaken,
}

/// Whether another active participant in the bingo has already linked `name`, ignoring case.
///
/// `except_participant_id` is left out of the search, so a participant is never in conflict with
/// themselves.
///
/// # Errors
/// Returns an error if the query fails.
pub async fn name_in_use(
    pool: &PgPool,
    bingo_id: i64,
    except_participant_id: i64,
    name: &str,
) -> Result<bool> {
    sqlx::query_scalar(
        "SELECT EXISTS (
             SELECT 1 FROM pvm_bingo.bingo_participants
             WHERE bingo_id = $1 AND id <> $2 AND removed_at IS NULL
               AND LOWER(runescape_name) = LOWER($3))",
    )
    .bind(bingo_id)
    .bind(except_participant_id)
    .bind(name)
    .fetch_one(pool)
    .await
    .with_context(|| format!("failed to check whether {name:?} is in use in bingo {bingo_id}"))
}

/// Sets the RuneScape name of a participant, replacing any name linked before.
///
/// Names are unique within a bingo ignoring case, so a name already linked by someone else in
/// the same bingo is reported as [`LinkOutcome::NameTaken`] and nothing changes. The caller is
/// expected to pass a name already cleaned and checked.
///
/// # Errors
/// Returns an error if the participant does not exist or the query fails.
pub async fn link_name(pool: &PgPool, participant_id: i64, name: &str) -> Result<LinkOutcome> {
    let result =
        sqlx::query("UPDATE pvm_bingo.bingo_participants SET runescape_name = $2 WHERE id = $1")
            .bind(participant_id)
            .bind(name)
            .execute(pool)
            .await;

    match result {
        Ok(done) if done.rows_affected() == 1 => Ok(LinkOutcome::Linked),
        Ok(_) => anyhow::bail!("participant {participant_id} does not exist"),
        Err(sqlx::Error::Database(error)) if error.is_unique_violation() => {
            Ok(LinkOutcome::NameTaken)
        }
        Err(error) => Err(error)
            .with_context(|| format!("failed to link {name:?} to participant {participant_id}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::participants::removal::*;
    use crate::db::participants::*;
    use crate::test_support::{insert_bingo, join_player};

    #[sqlx::test]
    async fn linking_stores_the_name(pool: PgPool) {
        let bingo_id = insert_bingo(&pool, "Winter").await;
        let participant = join_player(&pool, bingo_id, 42).await;

        let outcome = link_name(&pool, participant.id, "Test Player")
            .await
            .unwrap();

        assert_eq!(outcome, LinkOutcome::Linked);
        let stored = find(&pool, bingo_id, 42).await.unwrap().unwrap();
        assert_eq!(stored.runescape_name.as_deref(), Some("Test Player"));
    }

    #[sqlx::test]
    async fn linking_again_replaces_the_name_and_allows_the_same_one(pool: PgPool) {
        let bingo_id = insert_bingo(&pool, "Winter").await;
        let participant = join_player(&pool, bingo_id, 42).await;
        link_name(&pool, participant.id, "Example").await.unwrap();

        assert_eq!(
            link_name(&pool, participant.id, "Example").await.unwrap(),
            LinkOutcome::Linked
        );
        assert_eq!(
            link_name(&pool, participant.id, "Other Name")
                .await
                .unwrap(),
            LinkOutcome::Linked
        );

        let stored = find(&pool, bingo_id, 42).await.unwrap().unwrap();
        assert_eq!(stored.runescape_name.as_deref(), Some("Other Name"));
    }

    #[sqlx::test]
    async fn a_name_taken_by_someone_else_in_the_bingo_is_reported(pool: PgPool) {
        let bingo_id = insert_bingo(&pool, "Winter").await;
        let first = join_player(&pool, bingo_id, 1).await;
        let second = join_player(&pool, bingo_id, 2).await;
        link_name(&pool, first.id, "Test Player").await.unwrap();

        let outcome = link_name(&pool, second.id, "test player").await.unwrap();

        assert_eq!(outcome, LinkOutcome::NameTaken);
        let stored = find(&pool, bingo_id, 2).await.unwrap().unwrap();
        assert_eq!(stored.runescape_name, None);
    }

    #[sqlx::test]
    async fn the_same_name_is_fine_in_another_bingo(pool: PgPool) {
        let first = insert_bingo(&pool, "First").await;
        let second = insert_bingo(&pool, "Second").await;
        let one = join_player(&pool, first, 1).await;
        let two = join_player(&pool, second, 2).await;
        link_name(&pool, one.id, "Example").await.unwrap();

        assert_eq!(
            link_name(&pool, two.id, "Example").await.unwrap(),
            LinkOutcome::Linked
        );
    }

    #[sqlx::test]
    async fn linking_a_missing_participant_is_an_error(pool: PgPool) {
        assert!(link_name(&pool, 999, "Example").await.is_err());
    }

    #[sqlx::test]
    async fn a_removed_participants_name_can_be_linked_by_someone_else(pool: PgPool) {
        let bingo_id = insert_bingo(&pool, "Winter").await;
        let first = join_player(&pool, bingo_id, 1).await;
        let second = join_player(&pool, bingo_id, 2).await;
        link_name(&pool, first.id, "Test Player").await.unwrap();
        assert_eq!(
            link_name(&pool, second.id, "Test Player").await.unwrap(),
            LinkOutcome::NameTaken
        );

        remove(&pool, first.id, 99, false).await.unwrap();

        assert_eq!(
            link_name(&pool, second.id, "Test Player").await.unwrap(),
            LinkOutcome::Linked
        );
    }

    #[sqlx::test]
    async fn a_name_is_in_use_only_by_another_active_participant(pool: PgPool) {
        let bingo_id = insert_bingo(&pool, "Winter").await;
        let first = join_player(&pool, bingo_id, 1).await;
        let second = join_player(&pool, bingo_id, 2).await;
        link_name(&pool, first.id, "Test Player").await.unwrap();

        assert!(
            name_in_use(&pool, bingo_id, second.id, "test player")
                .await
                .unwrap()
        );
        assert!(
            !name_in_use(&pool, bingo_id, first.id, "Test Player")
                .await
                .unwrap()
        );
        assert!(
            !name_in_use(&pool, bingo_id, second.id, "Other Name")
                .await
                .unwrap()
        );

        remove(&pool, first.id, 99, false).await.unwrap();
        assert!(
            !name_in_use(&pool, bingo_id, second.id, "Test Player")
                .await
                .unwrap()
        );
    }
}
