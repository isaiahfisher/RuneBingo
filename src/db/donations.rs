use anyhow::{Context, Result};
use chrono::{DateTime, Utc};
use sqlx::PgPool;

/// A gift of gold to a bingo's prize pool, on top of entry fees.
///
/// `donor_discord_id` is empty for an anonymous donation. The donor does not have to have joined
/// the bingo.
#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct Donation {
    pub id: i64,
    pub bingo_id: i64,
    pub donor_discord_id: Option<i64>,
    pub amount: i64,
    pub recorded_by: i64,
    pub created_at: DateTime<Utc>,
}

/// Records a donation of `amount` gp to a bingo.
///
/// # Errors
/// Returns an error if `amount` is not positive, the bingo does not exist, or the query fails.
pub async fn add(
    pool: &PgPool,
    bingo_id: i64,
    donor_discord_id: Option<i64>,
    amount: i64,
    recorded_by: i64,
) -> Result<Donation> {
    sqlx::query_as::<_, Donation>(
        "INSERT INTO pvm_bingo.donations (bingo_id, donor_discord_id, amount, recorded_by)
         VALUES ($1, $2, $3, $4)
         RETURNING id, bingo_id, donor_discord_id, amount, recorded_by, created_at",
    )
    .bind(bingo_id)
    .bind(donor_discord_id)
    .bind(amount)
    .bind(recorded_by)
    .fetch_one(pool)
    .await
    .with_context(|| format!("failed to record a donation for bingo {bingo_id}"))
}

/// How many donations a bingo has.
///
/// # Errors
/// Returns an error if the query fails.
pub async fn count_for_bingo(pool: &PgPool, bingo_id: i64) -> Result<i64> {
    sqlx::query_scalar("SELECT COUNT(*) FROM pvm_bingo.donations WHERE bingo_id = $1")
        .bind(bingo_id)
        .fetch_one(pool)
        .await
        .with_context(|| format!("failed to count the donations of bingo {bingo_id}"))
}

/// One page of a bingo's donations, newest first.
///
/// # Errors
/// Returns an error if the query fails.
pub async fn list_for_bingo(
    pool: &PgPool,
    bingo_id: i64,
    limit: i64,
    offset: i64,
) -> Result<Vec<Donation>> {
    sqlx::query_as::<_, Donation>(
        "SELECT id, bingo_id, donor_discord_id, amount, recorded_by, created_at
         FROM pvm_bingo.donations
         WHERE bingo_id = $1
         ORDER BY id DESC
         LIMIT $2 OFFSET $3",
    )
    .bind(bingo_id)
    .bind(limit)
    .bind(offset)
    .fetch_all(pool)
    .await
    .with_context(|| format!("failed to list the donations of bingo {bingo_id}"))
}

/// Deletes a donation, for example one entered by mistake, and returns it.
///
/// The donation must belong to `bingo_id`, so an id from another bingo is never touched. Returns
/// `None` when there is no such donation in that bingo.
///
/// # Errors
/// Returns an error if the query fails.
pub async fn remove(pool: &PgPool, bingo_id: i64, donation_id: i64) -> Result<Option<Donation>> {
    sqlx::query_as::<_, Donation>(
        "DELETE FROM pvm_bingo.donations
         WHERE id = $1 AND bingo_id = $2
         RETURNING id, bingo_id, donor_discord_id, amount, recorded_by, created_at",
    )
    .bind(donation_id)
    .bind(bingo_id)
    .fetch_optional(pool)
    .await
    .with_context(|| format!("failed to delete donation {donation_id}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::bingos::{self, CreateOutcome, NewBingo};

    async fn bingo(pool: &PgPool, name: &str) -> i64 {
        let new = NewBingo {
            guild_id: 10,
            name: name.to_string(),
            starts_at: "2026-12-03T00:00:00Z".parse().unwrap(),
            ends_at: "2027-01-03T00:00:00Z".parse().unwrap(),
            board_rows: 3,
            board_columns: 3,
            member_fee: 0,
            guest_fee: 0,
            team_size: None,
        };
        let CreateOutcome::Created(bingo) = bingos::create(pool, &new).await.unwrap() else {
            panic!("expected the bingo to be created");
        };
        bingo.id
    }

    #[sqlx::test]
    async fn a_donation_is_stored_with_its_donor_and_recorder(pool: PgPool) {
        let bingo_id = bingo(&pool, "Winter").await;

        let donation = add(&pool, bingo_id, Some(42), 5_000_000, 99).await.unwrap();

        assert_eq!(donation.bingo_id, bingo_id);
        assert_eq!(donation.donor_discord_id, Some(42));
        assert_eq!(donation.amount, 5_000_000);
        assert_eq!(donation.recorded_by, 99);
    }

    #[sqlx::test]
    async fn an_anonymous_donation_has_no_donor(pool: PgPool) {
        let bingo_id = bingo(&pool, "Winter").await;

        let donation = add(&pool, bingo_id, None, 1_000, 99).await.unwrap();

        assert_eq!(donation.donor_discord_id, None);
    }

    #[sqlx::test]
    async fn the_same_donor_can_give_more_than_once(pool: PgPool) {
        let bingo_id = bingo(&pool, "Winter").await;
        add(&pool, bingo_id, Some(42), 1_000, 99).await.unwrap();
        add(&pool, bingo_id, Some(42), 2_000, 99).await.unwrap();

        assert_eq!(count_for_bingo(&pool, bingo_id).await.unwrap(), 2);
    }

    #[sqlx::test]
    async fn zero_and_negative_amounts_are_rejected(pool: PgPool) {
        let bingo_id = bingo(&pool, "Winter").await;

        assert!(add(&pool, bingo_id, None, 0, 99).await.is_err());
        assert!(add(&pool, bingo_id, None, -5, 99).await.is_err());
    }

    #[sqlx::test]
    async fn a_donation_for_a_missing_bingo_is_rejected(pool: PgPool) {
        assert!(add(&pool, 999, None, 1_000, 99).await.is_err());
    }

    #[sqlx::test]
    async fn the_list_is_newest_first_and_pages(pool: PgPool) {
        let bingo_id = bingo(&pool, "Winter").await;
        for amount in [1_000, 2_000, 3_000] {
            add(&pool, bingo_id, None, amount, 99).await.unwrap();
        }

        let first = list_for_bingo(&pool, bingo_id, 2, 0).await.unwrap();
        let second = list_for_bingo(&pool, bingo_id, 2, 2).await.unwrap();

        let amounts =
            |donations: &[Donation]| donations.iter().map(|d| d.amount).collect::<Vec<_>>();
        assert_eq!(amounts(&first), vec![3_000, 2_000]);
        assert_eq!(amounts(&second), vec![1_000]);
    }

    #[sqlx::test]
    async fn removing_returns_the_donation_and_only_within_its_bingo(pool: PgPool) {
        let winter = bingo(&pool, "Winter").await;
        let summer = bingo(&pool, "Summer").await;
        let donation = add(&pool, winter, None, 1_000, 99).await.unwrap();

        assert_eq!(remove(&pool, summer, donation.id).await.unwrap(), None);
        assert_eq!(count_for_bingo(&pool, winter).await.unwrap(), 1);

        let removed = remove(&pool, winter, donation.id).await.unwrap();

        assert_eq!(removed, Some(donation));
        assert_eq!(count_for_bingo(&pool, winter).await.unwrap(), 0);
    }
}
