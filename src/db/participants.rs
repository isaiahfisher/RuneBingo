use anyhow::{Context, Result};
use chrono::{DateTime, Utc};
use sqlx::PgPool;

/// A person signed up to a bingo.
#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct Participant {
    pub id: i64,
    pub bingo_id: i64,
    pub discord_id: i64,
    pub runescape_name: Option<String>,
    pub created_at: DateTime<Utc>,
}

/// The result of signing someone up.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum JoinOutcome {
    Joined(Participant),
    AlreadyJoined(Participant),
}

/// The result of linking a RuneScape name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LinkOutcome {
    Linked,
    NameTaken,
}

/// Signs a Discord user up to a bingo, with no RuneScape name linked yet.
///
/// The row's creation time is the moment they joined, and it starts their counting window.
/// Joining twice is an expected outcome, not an error: the existing row is returned unchanged.
///
/// # Errors
/// Returns an error if the bingo does not exist or the query fails.
pub async fn join(pool: &PgPool, bingo_id: i64, discord_id: i64) -> Result<JoinOutcome> {
    let created = sqlx::query_as::<_, Participant>(
        "INSERT INTO pvm_bingo.bingo_participants (bingo_id, discord_id)
         VALUES ($1, $2)
         ON CONFLICT (bingo_id, discord_id) DO NOTHING
         RETURNING id, bingo_id, discord_id, runescape_name, created_at",
    )
    .bind(bingo_id)
    .bind(discord_id)
    .fetch_optional(pool)
    .await
    .with_context(|| format!("failed to sign user {discord_id} up to bingo {bingo_id}"))?;

    if let Some(participant) = created {
        return Ok(JoinOutcome::Joined(participant));
    }

    let existing = find(pool, bingo_id, discord_id)
        .await?
        .context("participant vanished between the insert and the lookup")?;
    Ok(JoinOutcome::AlreadyJoined(existing))
}

/// Finds a user's sign-up for a bingo, if they have one.
///
/// # Errors
/// Returns an error if the query fails.
pub async fn find(pool: &PgPool, bingo_id: i64, discord_id: i64) -> Result<Option<Participant>> {
    sqlx::query_as::<_, Participant>(
        "SELECT id, bingo_id, discord_id, runescape_name, created_at
         FROM pvm_bingo.bingo_participants
         WHERE bingo_id = $1 AND discord_id = $2",
    )
    .bind(bingo_id)
    .bind(discord_id)
    .fetch_optional(pool)
    .await
    .with_context(|| format!("failed to look up user {discord_id} in bingo {bingo_id}"))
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

    async fn bingo(pool: &PgPool, name: &str) -> i64 {
        sqlx::query_scalar(
            "INSERT INTO pvm_bingo.bingos (name, guild_id, starts_at, ends_at, board_rows, board_columns)
             VALUES ($1, 1, '2026-12-01T00:00:00Z', '2026-12-08T00:00:00Z', 3, 3) RETURNING id",
        )
        .bind(name)
        .fetch_one(pool)
        .await
        .unwrap()
    }

    async fn joined(pool: &PgPool, bingo_id: i64, discord_id: i64) -> Participant {
        match join(pool, bingo_id, discord_id).await.unwrap() {
            JoinOutcome::Joined(participant) => participant,
            JoinOutcome::AlreadyJoined(_) => panic!("expected a fresh join"),
        }
    }

    #[sqlx::test]
    async fn joining_creates_a_participant_with_no_name(pool: PgPool) {
        let bingo_id = bingo(&pool, "Winter").await;

        let participant = joined(&pool, bingo_id, 42).await;

        assert_eq!(participant.bingo_id, bingo_id);
        assert_eq!(participant.discord_id, 42);
        assert_eq!(participant.runescape_name, None);
    }

    #[sqlx::test]
    async fn joining_twice_returns_the_original_row_unchanged(pool: PgPool) {
        let bingo_id = bingo(&pool, "Winter").await;
        let first = joined(&pool, bingo_id, 42).await;
        link_name(&pool, first.id, "Example").await.unwrap();

        let outcome = join(&pool, bingo_id, 42).await.unwrap();

        let JoinOutcome::AlreadyJoined(existing) = outcome else {
            panic!("expected AlreadyJoined");
        };
        assert_eq!(existing.id, first.id);
        assert_eq!(existing.created_at, first.created_at);
        assert_eq!(existing.runescape_name.as_deref(), Some("Example"));
    }

    #[sqlx::test]
    async fn the_same_person_can_join_different_bingos(pool: PgPool) {
        let first = bingo(&pool, "First").await;
        let second = bingo(&pool, "Second").await;

        joined(&pool, first, 42).await;

        assert!(matches!(
            join(&pool, second, 42).await.unwrap(),
            JoinOutcome::Joined(_)
        ));
    }

    #[sqlx::test]
    async fn joining_a_missing_bingo_is_an_error(pool: PgPool) {
        assert!(join(&pool, 999, 42).await.is_err());
    }

    #[sqlx::test]
    async fn find_returns_only_that_bingos_signup(pool: PgPool) {
        let first = bingo(&pool, "First").await;
        let second = bingo(&pool, "Second").await;
        let participant = joined(&pool, first, 42).await;

        assert_eq!(find(&pool, first, 42).await.unwrap(), Some(participant));
        assert_eq!(find(&pool, second, 42).await.unwrap(), None);
        assert_eq!(find(&pool, first, 43).await.unwrap(), None);
    }

    #[sqlx::test]
    async fn linking_stores_the_name(pool: PgPool) {
        let bingo_id = bingo(&pool, "Winter").await;
        let participant = joined(&pool, bingo_id, 42).await;

        let outcome = link_name(&pool, participant.id, "Test Player")
            .await
            .unwrap();

        assert_eq!(outcome, LinkOutcome::Linked);
        let stored = find(&pool, bingo_id, 42).await.unwrap().unwrap();
        assert_eq!(stored.runescape_name.as_deref(), Some("Test Player"));
    }

    #[sqlx::test]
    async fn linking_again_replaces_the_name_and_allows_the_same_one(pool: PgPool) {
        let bingo_id = bingo(&pool, "Winter").await;
        let participant = joined(&pool, bingo_id, 42).await;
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
        let bingo_id = bingo(&pool, "Winter").await;
        let first = joined(&pool, bingo_id, 1).await;
        let second = joined(&pool, bingo_id, 2).await;
        link_name(&pool, first.id, "Test Player").await.unwrap();

        let outcome = link_name(&pool, second.id, "test player").await.unwrap();

        assert_eq!(outcome, LinkOutcome::NameTaken);
        let stored = find(&pool, bingo_id, 2).await.unwrap().unwrap();
        assert_eq!(stored.runescape_name, None);
    }

    #[sqlx::test]
    async fn the_same_name_is_fine_in_another_bingo(pool: PgPool) {
        let first = bingo(&pool, "First").await;
        let second = bingo(&pool, "Second").await;
        let one = joined(&pool, first, 1).await;
        let two = joined(&pool, second, 2).await;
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
}
