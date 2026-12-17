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
    pub is_clan_member: bool,
    pub paid_at: Option<DateTime<Utc>>,
    pub paid_by: Option<i64>,
    pub removed_at: Option<DateTime<Utc>>,
    pub removed_by: Option<i64>,
    pub rejoined_at: Option<DateTime<Utc>>,
}

impl Participant {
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

/// The result of marking a participant's entry fee as paid.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PaymentOutcome {
    MarkedPaid,
    AlreadyPaid(DateTime<Utc>),
}

/// The result of linking a RuneScape name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LinkOutcome {
    Linked,
    NameTaken,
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
    let created = sqlx::query_as::<_, Participant>(
        "INSERT INTO pvm_bingo.bingo_participants (bingo_id, discord_id, is_clan_member)
         VALUES ($1, $2, $3)
         ON CONFLICT (bingo_id, discord_id) DO NOTHING
         RETURNING id, bingo_id, discord_id, runescape_name, created_at,
                   is_clan_member, paid_at, paid_by, removed_at, removed_by, rejoined_at",
    )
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
    sqlx::query_as::<_, Participant>(
        "SELECT id, bingo_id, discord_id, runescape_name, created_at,
                is_clan_member, paid_at, paid_by, removed_at, removed_by, rejoined_at
         FROM pvm_bingo.bingo_participants
         WHERE bingo_id = $1 AND discord_id = $2",
    )
    .bind(bingo_id)
    .bind(discord_id)
    .fetch_optional(pool)
    .await
    .with_context(|| format!("failed to look up user {discord_id} in bingo {bingo_id}"))
}

/// Marks a participant's entry fee as paid, recording who verified it and when.
///
/// Marking someone who is already paid changes nothing and reports when they were first marked.
///
/// # Errors
/// Returns an error if the participant does not exist or the query fails.
pub async fn mark_paid(
    pool: &PgPool,
    participant_id: i64,
    verified_by: i64,
) -> Result<PaymentOutcome> {
    let updated = sqlx::query(
        "UPDATE pvm_bingo.bingo_participants
         SET paid_at = NOW(), paid_by = $2
         WHERE id = $1 AND paid_at IS NULL",
    )
    .bind(participant_id)
    .bind(verified_by)
    .execute(pool)
    .await
    .with_context(|| format!("failed to mark participant {participant_id} as paid"))?;

    if updated.rows_affected() == 1 {
        return Ok(PaymentOutcome::MarkedPaid);
    }

    let paid_at: Option<Option<DateTime<Utc>>> =
        sqlx::query_scalar("SELECT paid_at FROM pvm_bingo.bingo_participants WHERE id = $1")
            .bind(participant_id)
            .fetch_optional(pool)
            .await
            .with_context(|| {
                format!("failed to read the payment of participant {participant_id}")
            })?;

    match paid_at {
        None => anyhow::bail!("participant {participant_id} does not exist"),
        Some(Some(paid_at)) => Ok(PaymentOutcome::AlreadyPaid(paid_at)),
        Some(None) => anyhow::bail!("the payment of participant {participant_id} just changed"),
    }
}

/// Clears a participant's paid mark. Returns whether they had been marked paid.
///
/// # Errors
/// Returns an error if the participant does not exist or the query fails.
pub async fn mark_unpaid(pool: &PgPool, participant_id: i64) -> Result<bool> {
    let was_paid: Option<bool> = sqlx::query_scalar(
        "UPDATE pvm_bingo.bingo_participants AS p
         SET paid_at = NULL, paid_by = NULL
         FROM pvm_bingo.bingo_participants AS before
         WHERE p.id = $1 AND before.id = p.id
         RETURNING before.paid_at IS NOT NULL",
    )
    .bind(participant_id)
    .fetch_optional(pool)
    .await
    .with_context(|| format!("failed to clear the payment of participant {participant_id}"))?;

    was_paid.with_context(|| format!("participant {participant_id} does not exist"))
}

/// Sets whether a participant is a clan member, which decides their entry fee.
///
/// # Errors
/// Returns an error if the participant does not exist or the query fails.
pub async fn set_clan_member(
    pool: &PgPool,
    participant_id: i64,
    is_clan_member: bool,
) -> Result<()> {
    let updated =
        sqlx::query("UPDATE pvm_bingo.bingo_participants SET is_clan_member = $2 WHERE id = $1")
            .bind(participant_id)
            .bind(is_clan_member)
            .execute(pool)
            .await
            .with_context(|| format!("failed to update participant {participant_id}"))?;

    if updated.rows_affected() != 1 {
        anyhow::bail!("participant {participant_id} does not exist");
    }
    Ok(())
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
    sqlx::query_as::<_, Participant>(
        "SELECT id, bingo_id, discord_id, runescape_name, created_at,
                is_clan_member, paid_at, paid_by, removed_at, removed_by, rejoined_at
         FROM pvm_bingo.bingo_participants
         WHERE bingo_id = $1 AND ($2::boolean IS NULL OR (paid_at IS NOT NULL) = $2)
         ORDER BY created_at, id
         LIMIT $3 OFFSET $4",
    )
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
        match join(pool, bingo_id, discord_id, false).await.unwrap() {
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
        let first = bingo(&pool, "First").await;
        let second = bingo(&pool, "Second").await;

        joined(&pool, first, 42).await;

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
    #[sqlx::test]
    async fn joining_records_whether_the_person_is_a_clan_member(pool: PgPool) {
        let bingo_id = bingo(&pool, "Winter").await;

        let JoinOutcome::Joined(member) = join(&pool, bingo_id, 1, true).await.unwrap() else {
            panic!("expected a fresh join");
        };
        let guest = joined(&pool, bingo_id, 2).await;

        assert!(member.is_clan_member);
        assert!(!guest.is_clan_member);
        assert!(!member.has_paid());
    }

    #[sqlx::test]
    async fn rejoining_does_not_change_clan_membership(pool: PgPool) {
        let bingo_id = bingo(&pool, "Winter").await;
        join(&pool, bingo_id, 1, true).await.unwrap();

        let JoinOutcome::AlreadyJoined(existing) = join(&pool, bingo_id, 1, false).await.unwrap()
        else {
            panic!("expected AlreadyJoined");
        };

        assert!(existing.is_clan_member);
    }

    #[sqlx::test]
    async fn marking_paid_records_who_and_when(pool: PgPool) {
        let bingo_id = bingo(&pool, "Winter").await;
        let participant = joined(&pool, bingo_id, 1).await;

        let outcome = mark_paid(&pool, participant.id, 99).await.unwrap();

        assert_eq!(outcome, PaymentOutcome::MarkedPaid);
        let stored = find(&pool, bingo_id, 1).await.unwrap().unwrap();
        assert!(stored.has_paid());
        assert_eq!(stored.paid_by, Some(99));
    }

    #[sqlx::test]
    async fn marking_paid_twice_keeps_the_first_verification(pool: PgPool) {
        let bingo_id = bingo(&pool, "Winter").await;
        let participant = joined(&pool, bingo_id, 1).await;
        mark_paid(&pool, participant.id, 99).await.unwrap();
        let first = find(&pool, bingo_id, 1).await.unwrap().unwrap();

        let outcome = mark_paid(&pool, participant.id, 100).await.unwrap();

        assert_eq!(outcome, PaymentOutcome::AlreadyPaid(first.paid_at.unwrap()));
        let stored = find(&pool, bingo_id, 1).await.unwrap().unwrap();
        assert_eq!(stored.paid_by, Some(99));
    }

    #[sqlx::test]
    async fn marking_unpaid_clears_the_record_and_reports_what_it_found(pool: PgPool) {
        let bingo_id = bingo(&pool, "Winter").await;
        let participant = joined(&pool, bingo_id, 1).await;
        mark_paid(&pool, participant.id, 99).await.unwrap();

        assert!(mark_unpaid(&pool, participant.id).await.unwrap());
        assert!(!mark_unpaid(&pool, participant.id).await.unwrap());

        let stored = find(&pool, bingo_id, 1).await.unwrap().unwrap();
        assert_eq!((stored.paid_at, stored.paid_by), (None, None));
    }

    #[sqlx::test]
    async fn payment_changes_on_a_missing_participant_are_errors(pool: PgPool) {
        assert!(mark_paid(&pool, 999, 99).await.is_err());
        assert!(mark_unpaid(&pool, 999).await.is_err());
        assert!(set_clan_member(&pool, 999, true).await.is_err());
    }

    #[sqlx::test]
    async fn clan_membership_can_be_corrected(pool: PgPool) {
        let bingo_id = bingo(&pool, "Winter").await;
        let participant = joined(&pool, bingo_id, 1).await;

        set_clan_member(&pool, participant.id, true).await.unwrap();

        let stored = find(&pool, bingo_id, 1).await.unwrap().unwrap();
        assert!(stored.is_clan_member);
    }

    #[sqlx::test]
    async fn listing_filters_by_paid_status_and_keeps_join_order(pool: PgPool) {
        let bingo_id = bingo(&pool, "Winter").await;
        let other = bingo(&pool, "Other").await;
        let first = joined(&pool, bingo_id, 1).await;
        joined(&pool, bingo_id, 2).await;
        let third = joined(&pool, bingo_id, 3).await;
        joined(&pool, other, 4).await;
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
        let bingo_id = bingo(&pool, "Winter").await;
        for discord_id in 1..=5 {
            joined(&pool, bingo_id, discord_id).await;
        }

        let second_page = list_for_bingo(&pool, bingo_id, None, 2, 2).await.unwrap();

        let ids: Vec<i64> = second_page.iter().map(|p| p.discord_id).collect();
        assert_eq!(ids, [3, 4]);
    }

    #[sqlx::test]
    async fn the_database_rejects_half_a_payment_record(pool: PgPool) {
        let bingo_id = bingo(&pool, "Winter").await;
        let participant = joined(&pool, bingo_id, 1).await;

        let result =
            sqlx::query("UPDATE pvm_bingo.bingo_participants SET paid_at = NOW() WHERE id = $1")
                .bind(participant.id)
                .execute(&pool)
                .await;

        assert!(result.is_err());
    }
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
        let bingo_id = bingo(&pool, "Winter").await;
        let participant = joined(&pool, bingo_id, 1).await;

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
        let bingo_id = bingo(&pool, "Winter").await;
        let participant = joined(&pool, bingo_id, 1).await;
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
        let bingo_id = bingo(&pool, "Winter").await;
        let removed = joined(&pool, bingo_id, 1).await;
        let other = joined(&pool, bingo_id, 2).await;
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
        let bingo_id = bingo(&pool, "Winter").await;
        let participant = joined(&pool, bingo_id, 1).await;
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
    async fn a_removed_participants_name_can_be_linked_by_someone_else(pool: PgPool) {
        let bingo_id = bingo(&pool, "Winter").await;
        let first = joined(&pool, bingo_id, 1).await;
        let second = joined(&pool, bingo_id, 2).await;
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
    async fn a_removed_person_cannot_join_again_but_their_row_is_returned(pool: PgPool) {
        let bingo_id = bingo(&pool, "Winter").await;
        let participant = joined(&pool, bingo_id, 1).await;
        remove(&pool, participant.id, 99, false).await.unwrap();

        let outcome = join(&pool, bingo_id, 1, false).await.unwrap();

        let JoinOutcome::AlreadyJoined(existing) = outcome else {
            panic!("expected AlreadyJoined");
        };
        assert!(existing.is_removed());
    }

    #[sqlx::test]
    async fn listing_still_includes_removed_participants(pool: PgPool) {
        let bingo_id = bingo(&pool, "Winter").await;
        let participant = joined(&pool, bingo_id, 1).await;
        mark_paid(&pool, participant.id, 99).await.unwrap();
        remove(&pool, participant.id, 99, false).await.unwrap();

        let listed = list_for_bingo(&pool, bingo_id, Some(true), 25, 0)
            .await
            .unwrap();

        assert_eq!(listed.len(), 1);
        assert!(listed[0].is_removed());
    }

    #[sqlx::test]
    async fn the_database_rejects_half_a_removal_record(pool: PgPool) {
        let bingo_id = bingo(&pool, "Winter").await;
        let participant = joined(&pool, bingo_id, 1).await;

        let result =
            sqlx::query("UPDATE pvm_bingo.bingo_participants SET removed_at = NOW() WHERE id = $1")
                .bind(participant.id)
                .execute(&pool)
                .await;

        assert!(result.is_err());
    }
    #[sqlx::test]
    async fn restoring_a_removed_participant_makes_them_active_again(pool: PgPool) {
        let bingo_id = bingo(&pool, "Winter").await;
        let participant = joined(&pool, bingo_id, 1).await;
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
        let bingo_id = bingo(&pool, "Winter").await;
        let participant = joined(&pool, bingo_id, 1).await;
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
        let bingo_id = bingo(&pool, "Winter").await;
        let first = joined(&pool, bingo_id, 1).await;
        let second = joined(&pool, bingo_id, 2).await;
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
        let bingo_id = bingo(&pool, "Winter").await;
        let participant = joined(&pool, bingo_id, 1).await;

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
        let bingo_id = bingo(&pool, "Winter").await;
        let participant = joined(&pool, bingo_id, 1).await;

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

    #[sqlx::test]
    async fn a_name_is_in_use_only_by_another_active_participant(pool: PgPool) {
        let bingo_id = bingo(&pool, "Winter").await;
        let first = joined(&pool, bingo_id, 1).await;
        let second = joined(&pool, bingo_id, 2).await;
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
