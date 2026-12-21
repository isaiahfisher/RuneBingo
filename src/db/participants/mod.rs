use anyhow::{Context, Result};
use chrono::{DateTime, Utc};
use sqlx::PgPool;

pub mod linking;
pub mod payment;
pub mod removal;

/// The columns of a participant row, in the order [`Participant`] reads them.
macro_rules! participant_columns {
    () => {
        "id, bingo_id, discord_id, runescape_name, created_at, is_clan_member, paid_at, paid_by, \
         removed_at, removed_by, rejoined_at"
    };
}

/// A person signed up to a bingo.
#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct Participant {
    pub id: i64,
    pub bingo_id: i64,
    pub discord_id: i64,
    pub runescape_name: Option<String>,
    pub created_at: DateTime<Utc>,
    pub is_clan_member: bool,
    pub paid_at: Option<DateTime<Utc>>,
    pub paid_by: Option<i64>,
    pub removed_at: Option<DateTime<Utc>>,
    pub removed_by: Option<i64>,
    pub rejoined_at: Option<DateTime<Utc>>,
}

/// When and by whom a participant's entry fee was marked as paid.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Payment {
    pub at: DateTime<Utc>,
    pub by: i64,
}

/// When and by whom a participant was removed from a bingo.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Removal {
    pub at: DateTime<Utc>,
    pub by: i64,
}

impl Participant {
    /// The payment record, or `None` while the fee is unpaid.
    ///
    /// Reads the paired `paid_at` and `paid_by` columns as one value, so callers cannot see one
    /// set without the other.
    pub fn payment(&self) -> Option<Payment> {
        Some(Payment {
            at: self.paid_at?,
            by: self.paid_by?,
        })
    }

    /// The removal record, or `None` while the participant is active.
    pub fn removal(&self) -> Option<Removal> {
        Some(Removal {
            at: self.removed_at?,
            by: self.removed_by?,
        })
    }

    /// Whether an admin has removed this participant from the bingo.
    pub fn is_removed(&self) -> bool {
        self.removed_at.is_some()
    }

    /// Whether an admin has marked this participant's entry fee as paid.
    pub fn has_paid(&self) -> bool {
        self.paid_at.is_some()
    }
}

/// The result of signing someone up.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum JoinOutcome {
    Joined(Participant),
    AlreadyJoined(Participant),
}

/// Signs a Discord user up to a bingo, with no RuneScape name linked yet.
///
/// `is_clan_member` decides which entry fee applies. The row's creation time is the moment they joined, and it starts their counting window.
/// Joining twice is an expected outcome, not an error: the existing row is returned unchanged.
///
/// # Errors
/// Returns an error if the bingo does not exist or the query fails.
pub async fn join(
    pool: &PgPool,
    bingo_id: i64,
    discord_id: i64,
    is_clan_member: bool,
) -> Result<JoinOutcome> {
    let created = sqlx::query_as::<_, Participant>(concat!(
        "INSERT INTO pvm_bingo.bingo_participants (bingo_id, discord_id, is_clan_member)
             VALUES ($1, $2, $3)
             ON CONFLICT (bingo_id, discord_id) DO NOTHING
             RETURNING ",
        participant_columns!()
    ))
    .bind(bingo_id)
    .bind(discord_id)
    .bind(is_clan_member)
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
    sqlx::query_as::<_, Participant>(concat!(
        "SELECT ",
        participant_columns!(),
        " FROM pvm_bingo.bingo_participants WHERE bingo_id = $1 AND discord_id = $2"
    ))
    .bind(bingo_id)
    .bind(discord_id)
    .fetch_optional(pool)
    .await
    .with_context(|| format!("failed to look up user {discord_id} in bingo {bingo_id}"))
}

/// Returns one page of a bingo's participants in the order they joined, optionally only those
/// who have paid (`Some(true)`) or have not (`Some(false)`). Removed participants are included,
/// so money paid by someone who was removed stays visible.
///
/// # Errors
/// Returns an error if the query fails.
pub async fn list_for_bingo(
    pool: &PgPool,
    bingo_id: i64,
    paid: Option<bool>,
    limit: i64,
    offset: i64,
) -> Result<Vec<Participant>> {
    sqlx::query_as::<_, Participant>(concat!(
        "SELECT ",
        participant_columns!(),
        " FROM pvm_bingo.bingo_participants
             WHERE bingo_id = $1 AND ($2::boolean IS NULL OR (paid_at IS NOT NULL) = $2)
             ORDER BY created_at, id
             LIMIT $3 OFFSET $4"
    ))
    .bind(bingo_id)
    .bind(paid)
    .bind(limit)
    .bind(offset)
    .fetch_all(pool)
    .await
    .with_context(|| format!("failed to list the participants of bingo {bingo_id}"))
}

/// Counts a bingo's participants, with the same optional paid filter as [`list_for_bingo`].
///
/// # Errors
/// Returns an error if the query fails.
pub async fn count_for_bingo(pool: &PgPool, bingo_id: i64, paid: Option<bool>) -> Result<i64> {
    sqlx::query_scalar(
        "SELECT COUNT(*) FROM pvm_bingo.bingo_participants
         WHERE bingo_id = $1 AND ($2::boolean IS NULL OR (paid_at IS NOT NULL) = $2)",
    )
    .bind(bingo_id)
    .bind(paid)
    .fetch_one(pool)
    .await
    .with_context(|| format!("failed to count the participants of bingo {bingo_id}"))
}

/// Counts a bingo's participants who have not been removed.
///
/// # Errors
/// Returns an error if the query fails.
pub async fn count_active(pool: &PgPool, bingo_id: i64) -> Result<i64> {
    sqlx::query_scalar(
        "SELECT COUNT(*) FROM pvm_bingo.bingo_participants
         WHERE bingo_id = $1 AND removed_at IS NULL",
    )
    .bind(bingo_id)
    .fetch_one(pool)
    .await
    .with_context(|| format!("failed to count the active participants of bingo {bingo_id}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::participants::linking::*;
    use crate::db::participants::payment::*;
    use crate::db::participants::removal::*;
    use crate::test_support::{insert_bingo, join_player};

    #[sqlx::test]
    async fn joining_creates_a_participant_with_no_name(pool: PgPool) {
        let bingo_id = insert_bingo(&pool, "Winter").await;

        let participant = join_player(&pool, bingo_id, 42).await;

        assert_eq!(participant.bingo_id, bingo_id);
        assert_eq!(participant.discord_id, 42);
        assert_eq!(participant.runescape_name, None);
    }

    #[sqlx::test]
    async fn joining_twice_returns_the_original_row_unchanged(pool: PgPool) {
        let bingo_id = insert_bingo(&pool, "Winter").await;
        let first = join_player(&pool, bingo_id, 42).await;
        link_name(&pool, first.id, "Example").await.unwrap();

        let outcome = join(&pool, bingo_id, 42, false).await.unwrap();

        let JoinOutcome::AlreadyJoined(existing) = outcome else {
            panic!("expected AlreadyJoined");
        };
        assert_eq!(existing.id, first.id);
        assert_eq!(existing.created_at, first.created_at);
        assert_eq!(existing.runescape_name.as_deref(), Some("Example"));
    }

    #[sqlx::test]
    async fn the_same_person_can_join_different_bingos(pool: PgPool) {
        let first = insert_bingo(&pool, "First").await;
        let second = insert_bingo(&pool, "Second").await;

        join_player(&pool, first, 42).await;

        assert!(matches!(
            join(&pool, second, 42, false).await.unwrap(),
            JoinOutcome::Joined(_)
        ));
    }

    #[sqlx::test]
    async fn joining_a_missing_bingo_is_an_error(pool: PgPool) {
        assert!(join(&pool, 999, 42, false).await.is_err());
    }

    #[sqlx::test]
    async fn find_returns_only_that_bingos_signup(pool: PgPool) {
        let first = insert_bingo(&pool, "First").await;
        let second = insert_bingo(&pool, "Second").await;
        let participant = join_player(&pool, first, 42).await;

        assert_eq!(find(&pool, first, 42).await.unwrap(), Some(participant));
        assert_eq!(find(&pool, second, 42).await.unwrap(), None);
        assert_eq!(find(&pool, first, 43).await.unwrap(), None);
    }

    #[sqlx::test]
    async fn joining_records_whether_the_person_is_a_clan_member(pool: PgPool) {
        let bingo_id = insert_bingo(&pool, "Winter").await;

        let JoinOutcome::Joined(member) = join(&pool, bingo_id, 1, true).await.unwrap() else {
            panic!("expected a fresh join");
        };
        let guest = join_player(&pool, bingo_id, 2).await;

        assert!(member.is_clan_member);
        assert!(!guest.is_clan_member);
        assert!(!member.has_paid());
    }

    #[sqlx::test]
    async fn rejoining_does_not_change_clan_membership(pool: PgPool) {
        let bingo_id = insert_bingo(&pool, "Winter").await;
        join(&pool, bingo_id, 1, true).await.unwrap();

        let JoinOutcome::AlreadyJoined(existing) = join(&pool, bingo_id, 1, false).await.unwrap()
        else {
            panic!("expected AlreadyJoined");
        };

        assert!(existing.is_clan_member);
    }

    #[sqlx::test]
    async fn listing_filters_by_paid_status_and_keeps_join_order(pool: PgPool) {
        let bingo_id = insert_bingo(&pool, "Winter").await;
        let other = insert_bingo(&pool, "Other").await;
        let first = join_player(&pool, bingo_id, 1).await;
        join_player(&pool, bingo_id, 2).await;
        let third = join_player(&pool, bingo_id, 3).await;
        join_player(&pool, other, 4).await;
        mark_paid(&pool, first.id, 99).await.unwrap();
        mark_paid(&pool, third.id, 99).await.unwrap();

        let discord_ids = |people: Vec<Participant>| -> Vec<i64> {
            people.into_iter().map(|p| p.discord_id).collect()
        };

        let everyone = list_for_bingo(&pool, bingo_id, None, 25, 0).await.unwrap();
        let paid = list_for_bingo(&pool, bingo_id, Some(true), 25, 0)
            .await
            .unwrap();
        let unpaid = list_for_bingo(&pool, bingo_id, Some(false), 25, 0)
            .await
            .unwrap();

        assert_eq!(discord_ids(everyone), [1, 2, 3]);
        assert_eq!(discord_ids(paid), [1, 3]);
        assert_eq!(discord_ids(unpaid), [2]);
        assert_eq!(count_for_bingo(&pool, bingo_id, None).await.unwrap(), 3);
        assert_eq!(
            count_for_bingo(&pool, bingo_id, Some(true)).await.unwrap(),
            2
        );
        assert_eq!(
            count_for_bingo(&pool, bingo_id, Some(false)).await.unwrap(),
            1
        );
    }

    #[sqlx::test]
    async fn listing_pages_through_participants(pool: PgPool) {
        let bingo_id = insert_bingo(&pool, "Winter").await;
        for discord_id in 1..=5 {
            join_player(&pool, bingo_id, discord_id).await;
        }

        let second_page = list_for_bingo(&pool, bingo_id, None, 2, 2).await.unwrap();

        let ids: Vec<i64> = second_page.iter().map(|p| p.discord_id).collect();
        assert_eq!(ids, [3, 4]);
    }

    #[sqlx::test]
    async fn a_removed_person_cannot_join_again_but_their_row_is_returned(pool: PgPool) {
        let bingo_id = insert_bingo(&pool, "Winter").await;
        let participant = join_player(&pool, bingo_id, 1).await;
        remove(&pool, participant.id, 99, false).await.unwrap();

        let outcome = join(&pool, bingo_id, 1, false).await.unwrap();

        let JoinOutcome::AlreadyJoined(existing) = outcome else {
            panic!("expected AlreadyJoined");
        };
        assert!(existing.is_removed());
    }

    #[sqlx::test]
    async fn listing_still_includes_removed_participants(pool: PgPool) {
        let bingo_id = insert_bingo(&pool, "Winter").await;
        let participant = join_player(&pool, bingo_id, 1).await;
        mark_paid(&pool, participant.id, 99).await.unwrap();
        remove(&pool, participant.id, 99, false).await.unwrap();

        let listed = list_for_bingo(&pool, bingo_id, Some(true), 25, 0)
            .await
            .unwrap();

        assert_eq!(listed.len(), 1);
        assert!(listed[0].is_removed());
    }
}
