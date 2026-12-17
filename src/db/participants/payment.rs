use anyhow::{Context, Result};
use chrono::{DateTime, Utc};
use sqlx::PgPool;

/// The result of marking a participant's entry fee as paid.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PaymentOutcome {
    MarkedPaid,
    AlreadyPaid(DateTime<Utc>),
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::participants::*;
    use crate::test_support::{insert_bingo, join_player};

    #[sqlx::test]
    async fn marking_paid_records_who_and_when(pool: PgPool) {
        let bingo_id = insert_bingo(&pool, "Winter").await;
        let participant = join_player(&pool, bingo_id, 1).await;

        let outcome = mark_paid(&pool, participant.id, 99).await.unwrap();

        assert_eq!(outcome, PaymentOutcome::MarkedPaid);
        let stored = find(&pool, bingo_id, 1).await.unwrap().unwrap();
        assert!(stored.has_paid());
        assert_eq!(stored.paid_by, Some(99));
    }

    #[sqlx::test]
    async fn marking_paid_twice_keeps_the_first_verification(pool: PgPool) {
        let bingo_id = insert_bingo(&pool, "Winter").await;
        let participant = join_player(&pool, bingo_id, 1).await;
        mark_paid(&pool, participant.id, 99).await.unwrap();
        let first = find(&pool, bingo_id, 1).await.unwrap().unwrap();

        let outcome = mark_paid(&pool, participant.id, 100).await.unwrap();

        assert_eq!(outcome, PaymentOutcome::AlreadyPaid(first.paid_at.unwrap()));
        let stored = find(&pool, bingo_id, 1).await.unwrap().unwrap();
        assert_eq!(stored.paid_by, Some(99));
    }

    #[sqlx::test]
    async fn marking_unpaid_clears_the_record_and_reports_what_it_found(pool: PgPool) {
        let bingo_id = insert_bingo(&pool, "Winter").await;
        let participant = join_player(&pool, bingo_id, 1).await;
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
        let bingo_id = insert_bingo(&pool, "Winter").await;
        let participant = join_player(&pool, bingo_id, 1).await;

        set_clan_member(&pool, participant.id, true).await.unwrap();

        let stored = find(&pool, bingo_id, 1).await.unwrap().unwrap();
        assert!(stored.is_clan_member);
    }

    #[sqlx::test]
    async fn the_database_rejects_half_a_payment_record(pool: PgPool) {
        let bingo_id = insert_bingo(&pool, "Winter").await;
        let participant = join_player(&pool, bingo_id, 1).await;

        let result =
            sqlx::query("UPDATE pvm_bingo.bingo_participants SET paid_at = NOW() WHERE id = $1")
                .bind(participant.id)
                .execute(&pool)
                .await;

        assert!(result.is_err());
    }
}
