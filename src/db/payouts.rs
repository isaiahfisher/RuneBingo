use anyhow::{Context, Result};
use chrono::{DateTime, Utc};
use sqlx::PgPool;

use crate::payout::{PayoutStyle, Prize};

/// A lottery that has been drawn: the winners, as team ids or Discord ids depending on how it
/// draws, in the order drawn, and who drew it and when.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LotteryDraw {
    pub winners: Vec<i64>,
    pub drawn_at: DateTime<Utc>,
    pub drawn_by: i64,
}

/// A bingo's payout style, if one is set.
///
/// # Errors
/// Returns an error if the query fails or the stored style cannot be read.
pub async fn style(pool: &PgPool, bingo_id: i64) -> Result<Option<PayoutStyle>> {
    let row: Option<(String, String)> = sqlx::query_as(
        "SELECT kind, settings::TEXT FROM pvm_bingo.bingo_rulesets
         WHERE bingo_id = $1 AND kind LIKE 'payout\\_%'",
    )
    .bind(bingo_id)
    .fetch_optional(pool)
    .await
    .with_context(|| format!("failed to read the payout style of bingo {bingo_id}"))?;
    row.map(|(kind, settings)| PayoutStyle::from_stored(&kind, &settings))
        .transpose()
}

/// Sets a bingo's payout style, replacing any other, or removes it with `None`.
///
/// # Errors
/// Returns an error if the bingo does not exist or a query fails.
pub async fn set_style(
    pool: &PgPool,
    bingo_id: i64,
    style: Option<PayoutStyle>,
    set_by: i64,
) -> Result<()> {
    let mut transaction = pool
        .begin()
        .await
        .context("failed to start a transaction")?;
    sqlx::query(
        "DELETE FROM pvm_bingo.bingo_rulesets WHERE bingo_id = $1 AND kind LIKE 'payout\\_%'",
    )
    .bind(bingo_id)
    .execute(&mut *transaction)
    .await
    .with_context(|| format!("failed to clear the payout style of bingo {bingo_id}"))?;
    if let Some(style) = style {
        sqlx::query(
            "INSERT INTO pvm_bingo.bingo_rulesets (bingo_id, kind, settings, created_by)
             VALUES ($1, $2, $3::JSONB, $4)",
        )
        .bind(bingo_id)
        .bind(style.kind())
        .bind(style.settings_json())
        .bind(set_by)
        .execute(&mut *transaction)
        .await
        .with_context(|| format!("failed to set the payout style of bingo {bingo_id}"))?;
    }
    transaction
        .commit()
        .await
        .context("failed to commit the payout style")
}

/// A bingo's item prizes, best place first.
///
/// # Errors
/// Returns an error if the query fails.
pub async fn prizes(pool: &PgPool, bingo_id: i64) -> Result<Vec<Prize>> {
    sqlx::query_as::<_, Prize>(
        "SELECT place, prize, per_player FROM pvm_bingo.special_payouts
         WHERE bingo_id = $1 ORDER BY place",
    )
    .bind(bingo_id)
    .fetch_all(pool)
    .await
    .with_context(|| format!("failed to read the prizes of bingo {bingo_id}"))
}

/// Sets the item prize for a place, replacing what it was.
///
/// # Errors
/// Returns an error if the bingo does not exist, the place or prize breaks a constraint, or the
/// query fails.
pub async fn set_prize(pool: &PgPool, bingo_id: i64, prize: &Prize, set_by: i64) -> Result<()> {
    sqlx::query(
        "INSERT INTO pvm_bingo.special_payouts (bingo_id, place, prize, per_player, created_by)
         VALUES ($1, $2, $3, $4, $5)
         ON CONFLICT (bingo_id, place) DO UPDATE SET
             prize = EXCLUDED.prize,
             per_player = EXCLUDED.per_player,
             created_by = EXCLUDED.created_by,
             created_at = NOW()",
    )
    .bind(bingo_id)
    .bind(prize.place)
    .bind(&prize.prize)
    .bind(prize.per_player)
    .bind(set_by)
    .execute(pool)
    .await
    .with_context(|| format!("failed to set a prize of bingo {bingo_id}"))?;
    Ok(())
}

/// Removes the item prize for a place. Returns whether there was one.
///
/// # Errors
/// Returns an error if the query fails.
pub async fn remove_prize(pool: &PgPool, bingo_id: i64, place: i32) -> Result<bool> {
    let done =
        sqlx::query("DELETE FROM pvm_bingo.special_payouts WHERE bingo_id = $1 AND place = $2")
            .bind(bingo_id)
            .bind(place)
            .execute(pool)
            .await
            .with_context(|| format!("failed to remove a prize of bingo {bingo_id}"))?;
    Ok(done.rows_affected() == 1)
}

/// The bingo's lottery draw, if it has been drawn.
///
/// # Errors
/// Returns an error if the query fails.
pub async fn lottery_draw(pool: &PgPool, bingo_id: i64) -> Result<Option<LotteryDraw>> {
    let row = sqlx::query_as::<_, DrawRow>(
        "SELECT lottery_winners, lottery_drawn_at, lottery_drawn_by
         FROM pvm_bingo.bingos WHERE id = $1",
    )
    .bind(bingo_id)
    .fetch_optional(pool)
    .await
    .with_context(|| format!("failed to read the lottery of bingo {bingo_id}"))?;
    Ok(row.and_then(|row| {
        Some(LotteryDraw {
            winners: row.lottery_winners?,
            drawn_at: row.lottery_drawn_at?,
            drawn_by: row.lottery_drawn_by?,
        })
    }))
}

#[derive(sqlx::FromRow)]
struct DrawRow {
    lottery_winners: Option<Vec<i64>>,
    lottery_drawn_at: Option<DateTime<Utc>>,
    lottery_drawn_by: Option<i64>,
}

/// Stores a lottery draw, unless the bingo's lottery was already drawn. Returns whether it was
/// stored, so a draw can never be redone.
///
/// # Errors
/// Returns an error if the query fails.
pub async fn record_draw(pool: &PgPool, bingo_id: i64, draw: &LotteryDraw) -> Result<bool> {
    let done = sqlx::query(
        "UPDATE pvm_bingo.bingos
         SET lottery_winners = $2, lottery_drawn_at = $3, lottery_drawn_by = $4
         WHERE id = $1 AND lottery_drawn_at IS NULL",
    )
    .bind(bingo_id)
    .bind(&draw.winners)
    .bind(draw.drawn_at)
    .bind(draw.drawn_by)
    .execute(pool)
    .await
    .with_context(|| format!("failed to store the lottery of bingo {bingo_id}"))?;
    Ok(done.rows_affected() == 1)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::rulesets;
    use crate::payout::DrawUnit;
    use crate::scoring::rulesets::Ruleset;
    use crate::test_support::{at, insert_bingo};

    #[sqlx::test]
    async fn a_bingo_has_one_payout_style_kept_apart_from_scoring_rulesets(pool: PgPool) {
        let bingo_id = insert_bingo(&pool, "Winter").await;
        rulesets::add(&pool, bingo_id, Ruleset::RowBonus { points: 2 }, 99)
            .await
            .unwrap();
        assert_eq!(style(&pool, bingo_id).await.unwrap(), None);

        set_style(&pool, bingo_id, Some(PayoutStyle::TopThree), 99)
            .await
            .unwrap();
        let lottery = PayoutStyle::Lottery {
            winners: 2,
            unit: DrawUnit::Player,
        };
        set_style(&pool, bingo_id, Some(lottery), 99).await.unwrap();

        assert_eq!(style(&pool, bingo_id).await.unwrap(), Some(lottery));
        assert_eq!(
            rulesets::list(&pool, bingo_id).await.unwrap(),
            [Ruleset::RowBonus { points: 2 }]
        );

        set_style(&pool, bingo_id, None, 99).await.unwrap();
        assert_eq!(style(&pool, bingo_id).await.unwrap(), None);
        assert_eq!(rulesets::list(&pool, bingo_id).await.unwrap().len(), 1);
    }

    #[sqlx::test]
    async fn prizes_are_set_per_place_replaced_and_removed(pool: PgPool) {
        let bingo_id = insert_bingo(&pool, "Winter").await;
        let prize = |place: i32, name: &str, per_player: bool| Prize {
            place,
            prize: name.to_string(),
            per_player,
        };

        set_prize(&pool, bingo_id, &prize(2, "Sirenic scale", false), 99)
            .await
            .unwrap();
        set_prize(&pool, bingo_id, &prize(1, "Aurora dye", true), 99)
            .await
            .unwrap();
        set_prize(&pool, bingo_id, &prize(2, "Ice dye", true), 99)
            .await
            .unwrap();

        assert_eq!(
            prizes(&pool, bingo_id).await.unwrap(),
            [prize(1, "Aurora dye", true), prize(2, "Ice dye", true)]
        );
        assert!(remove_prize(&pool, bingo_id, 2).await.unwrap());
        assert!(!remove_prize(&pool, bingo_id, 2).await.unwrap());
        assert!(
            set_prize(&pool, bingo_id, &prize(26, "Too far", true), 99)
                .await
                .is_err()
        );
    }

    #[sqlx::test]
    async fn a_lottery_is_drawn_once(pool: PgPool) {
        let bingo_id = insert_bingo(&pool, "Winter").await;
        assert_eq!(lottery_draw(&pool, bingo_id).await.unwrap(), None);
        let first = LotteryDraw {
            winners: vec![3, 1],
            drawn_at: at("2027-01-09T00:00:00Z"),
            drawn_by: 99,
        };

        assert!(record_draw(&pool, bingo_id, &first).await.unwrap());
        let again = LotteryDraw {
            winners: vec![2],
            ..first.clone()
        };
        assert!(!record_draw(&pool, bingo_id, &again).await.unwrap());

        assert_eq!(lottery_draw(&pool, bingo_id).await.unwrap(), Some(first));
    }
}
