use anyhow::{Context, Result, anyhow};
use chrono::{DateTime, Utc};
use sqlx::PgPool;

/// A bingo as stored in the database.
#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct Bingo {
    pub id: i64,
    pub name: String,
    pub guild_id: i64,
    pub starts_at: DateTime<Utc>,
    pub ends_at: DateTime<Utc>,
    pub board_rows: i32,
    pub board_columns: i32,
}

/// The values needed to create a bingo.
///
/// The database enforces the same rules as the checks in the command layer (trimmed name of
/// 1-100 characters, positive board size, end after start), so a value that skips validation is
/// rejected by Postgres with an error and not stored.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewBingo {
    pub guild_id: i64,
    pub name: String,
    pub starts_at: DateTime<Utc>,
    pub ends_at: DateTime<Utc>,
    pub board_rows: i32,
    pub board_columns: i32,
}

/// The result of trying to create a bingo.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CreateOutcome {
    Created(Bingo),
    NameTaken,
}

/// Creates a bingo, unless the guild already has one with the same name (ignoring case).
///
/// A name clash is an expected outcome, not an error, so callers can tell the user instead of
/// reporting a failure.
///
/// # Errors
/// Returns an error if the query fails, including when a value breaks a table constraint.
pub async fn create(pool: &PgPool, new: &NewBingo) -> Result<CreateOutcome> {
    let created = sqlx::query_as::<_, Bingo>(
        "INSERT INTO pvm_bingo.bingos
             (name, guild_id, starts_at, ends_at, board_rows, board_columns)
         VALUES ($1, $2, $3, $4, $5, $6)
         ON CONFLICT (guild_id, (LOWER(name))) DO NOTHING
         RETURNING id, name, guild_id, starts_at, ends_at, board_rows, board_columns",
    )
    .bind(&new.name)
    .bind(new.guild_id)
    .bind(new.starts_at)
    .bind(new.ends_at)
    .bind(new.board_rows)
    .bind(new.board_columns)
    .fetch_optional(pool)
    .await
    .with_context(|| format!("failed to create bingo {:?}", new.name))?;

    Ok(match created {
        Some(bingo) => CreateOutcome::Created(bingo),
        None => CreateOutcome::NameTaken,
    })
}

/// The period during which a participant's drops count.
///
/// It starts at the later of the bingo's start time and the moment the participant signed up,
/// and ends at the bingo's end time. Both ends are inclusive: a drop at exactly `starts_at` or
/// exactly `ends_at` counts. If someone signs up after the bingo has ended, `starts_at` is
/// after `ends_at` and nothing is contained.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CountingWindow {
    pub starts_at: DateTime<Utc>,
    pub ends_at: DateTime<Utc>,
}

impl CountingWindow {
    /// Whether a moment falls inside the window, boundaries included.
    pub fn contains(&self, moment: DateTime<Utc>) -> bool {
        moment >= self.starts_at && moment <= self.ends_at
    }
}

/// Looks up the period during which a participant's drops count.
///
/// The start is the later of the bingo's `starts_at` and the participant's `created_at`, so a
/// drop from before they signed up does not count even if the bingo was already running.
///
/// # Errors
/// Returns an error if the participant does not exist or the query fails.
pub async fn window_for_participant(pool: &PgPool, participant_id: i64) -> Result<CountingWindow> {
    let row = sqlx::query_as::<_, (DateTime<Utc>, DateTime<Utc>)>(
        "SELECT GREATEST(b.starts_at, p.created_at), b.ends_at
         FROM pvm_bingo.bingo_participants p
         JOIN pvm_bingo.bingos b ON b.id = p.bingo_id
         WHERE p.id = $1",
    )
    .bind(participant_id)
    .fetch_optional(pool)
    .await
    .with_context(|| {
        format!("failed to look up the counting window of participant {participant_id}")
    })?;

    row.map(|(starts_at, ends_at)| CountingWindow { starts_at, ends_at })
        .ok_or_else(|| anyhow!("participant {participant_id} does not exist"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(timestamp: &str) -> DateTime<Utc> {
        timestamp.parse().unwrap()
    }

    fn window() -> CountingWindow {
        CountingWindow {
            starts_at: at("2026-12-01T00:00:00Z"),
            ends_at: at("2026-12-08T00:00:00Z"),
        }
    }

    fn new_bingo(guild_id: i64, name: &str) -> NewBingo {
        NewBingo {
            guild_id,
            name: name.to_string(),
            starts_at: at("2026-12-03T00:00:00Z"),
            ends_at: at("2027-01-03T00:00:00Z"),
            board_rows: 3,
            board_columns: 5,
        }
    }

    #[sqlx::test]
    async fn create_returns_the_stored_bingo(pool: PgPool) {
        let outcome = create(&pool, &new_bingo(10, "Winter Bingo")).await.unwrap();

        let CreateOutcome::Created(bingo) = outcome else {
            panic!("expected the bingo to be created");
        };
        assert_eq!(bingo.name, "Winter Bingo");
        assert_eq!(bingo.guild_id, 10);
        assert_eq!(bingo.starts_at, at("2026-12-03T00:00:00Z"));
        assert_eq!(bingo.ends_at, at("2027-01-03T00:00:00Z"));
        assert_eq!((bingo.board_rows, bingo.board_columns), (3, 5));
    }

    #[sqlx::test]
    async fn a_name_clash_in_the_same_guild_is_reported_not_created(pool: PgPool) {
        create(&pool, &new_bingo(10, "Winter Bingo")).await.unwrap();

        let outcome = create(&pool, &new_bingo(10, "winter bingo")).await.unwrap();

        assert_eq!(outcome, CreateOutcome::NameTaken);
        let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM pvm_bingo.bingos")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(count, 1);
    }

    #[sqlx::test]
    async fn the_same_name_is_allowed_in_another_guild(pool: PgPool) {
        create(&pool, &new_bingo(10, "Winter Bingo")).await.unwrap();

        let outcome = create(&pool, &new_bingo(11, "Winter Bingo")).await.unwrap();

        assert!(matches!(outcome, CreateOutcome::Created(_)));
    }

    #[sqlx::test]
    async fn a_value_that_breaks_a_constraint_is_an_error(pool: PgPool) {
        let mut bingo = new_bingo(10, "Backwards");
        bingo.ends_at = bingo.starts_at;

        assert!(create(&pool, &bingo).await.is_err());
    }

    async fn participant_signed_up_at(pool: &PgPool, signed_up: &str) -> i64 {
        let bingo_id: i64 = sqlx::query_scalar(
            "INSERT INTO pvm_bingo.bingos (name, guild_id, starts_at, ends_at, board_rows, board_columns)
             VALUES ('Test Bingo', 1, '2026-12-01T00:00:00Z', '2026-12-08T00:00:00Z', 3, 3)
             ON CONFLICT (guild_id, (LOWER(name))) DO UPDATE SET name = pvm_bingo.bingos.name
             RETURNING id",
        )
        .fetch_one(pool)
        .await
        .unwrap();

        sqlx::query_scalar(
            "INSERT INTO pvm_bingo.bingo_participants (discord_id, bingo_id, created_at)
             VALUES (1, $1, $2::timestamptz) RETURNING id",
        )
        .bind(bingo_id)
        .bind(signed_up)
        .fetch_one(pool)
        .await
        .unwrap()
    }

    #[test]
    fn a_moment_inside_the_window_is_contained() {
        assert!(window().contains(at("2026-12-04T12:00:00Z")));
    }

    #[test]
    fn both_boundaries_are_inclusive() {
        assert!(window().contains(at("2026-12-01T00:00:00Z")));
        assert!(window().contains(at("2026-12-08T00:00:00Z")));
    }

    #[test]
    fn a_moment_one_second_outside_is_not_contained() {
        assert!(!window().contains(at("2026-11-30T23:59:59Z")));
        assert!(!window().contains(at("2026-12-08T00:00:01Z")));
    }

    #[sqlx::test]
    async fn signing_up_before_the_bingo_starts_uses_the_bingos_start(pool: PgPool) {
        let id = participant_signed_up_at(&pool, "2026-11-20T09:00:00Z").await;

        assert_eq!(window_for_participant(&pool, id).await.unwrap(), window());
    }

    #[sqlx::test]
    async fn signing_up_during_the_bingo_starts_the_window_at_signup(pool: PgPool) {
        let id = participant_signed_up_at(&pool, "2026-12-04T12:30:00Z").await;

        let found = window_for_participant(&pool, id).await.unwrap();

        assert_eq!(found.starts_at, at("2026-12-04T12:30:00Z"));
        assert_eq!(found.ends_at, at("2026-12-08T00:00:00Z"));
    }

    #[sqlx::test]
    async fn signing_up_after_the_bingo_ends_leaves_nothing_to_count(pool: PgPool) {
        let id = participant_signed_up_at(&pool, "2026-12-09T00:00:00Z").await;

        let found = window_for_participant(&pool, id).await.unwrap();

        assert!(!found.contains(at("2026-12-05T00:00:00Z")));
        assert!(!found.contains(at("2026-12-09T00:00:00Z")));
        assert!(!found.contains(at("2026-12-10T00:00:00Z")));
    }

    #[sqlx::test]
    async fn an_unknown_participant_is_an_error(pool: PgPool) {
        assert!(window_for_participant(&pool, 999).await.is_err());
    }
}
