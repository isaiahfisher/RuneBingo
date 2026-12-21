use anyhow::{Context, Result};
use chrono::{DateTime, Utc};
use sqlx::PgPool;

use crate::scoring::rulesets::{Ruleset, RulesetKind};

/// Whether adding a ruleset switched it on or changed the settings of one already on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AddOutcome {
    Added,
    Updated,
}

/// The scoring rulesets switched on for a bingo, in a fixed order. The payout style, stored in
/// the same table, is read by `db::payouts` instead.
///
/// # Errors
/// Returns an error if the query fails or a stored ruleset cannot be read.
pub async fn list(pool: &PgPool, bingo_id: i64) -> Result<Vec<Ruleset>> {
    let rows: Vec<(String, String)> = sqlx::query_as(
        "SELECT kind, settings::TEXT FROM pvm_bingo.bingo_rulesets
         WHERE bingo_id = $1 AND kind NOT LIKE 'payout\\_%' ORDER BY kind",
    )
    .bind(bingo_id)
    .fetch_all(pool)
    .await
    .with_context(|| format!("failed to read the rulesets of bingo {bingo_id}"))?;
    let mut rulesets = rows
        .iter()
        .map(|(kind, settings)| Ruleset::from_stored(kind, settings))
        .collect::<Result<Vec<_>>>()?;
    rulesets.sort_by_key(|ruleset| ruleset.kind());
    Ok(rulesets)
}

/// Switches a ruleset on for a bingo, or replaces the settings of the same kind if it is on.
///
/// # Errors
/// Returns an error if the bingo does not exist or the query fails.
pub async fn add(
    pool: &PgPool,
    bingo_id: i64,
    ruleset: Ruleset,
    added_by: i64,
) -> Result<AddOutcome> {
    let inserted: bool = sqlx::query_scalar(
        "INSERT INTO pvm_bingo.bingo_rulesets (bingo_id, kind, settings, created_by)
         VALUES ($1, $2, $3::JSONB, $4)
         ON CONFLICT (bingo_id, kind) DO UPDATE SET
             settings = EXCLUDED.settings,
             created_by = EXCLUDED.created_by,
             created_at = NOW()
         RETURNING (xmax = 0)",
    )
    .bind(bingo_id)
    .bind(ruleset.kind().as_str())
    .bind(ruleset.settings_json())
    .bind(added_by)
    .fetch_one(pool)
    .await
    .with_context(|| format!("failed to add a ruleset to bingo {bingo_id}"))?;
    Ok(if inserted {
        AddOutcome::Added
    } else {
        AddOutcome::Updated
    })
}

/// The bingos using a ruleset that ended between `ended_after` and `ended_before`.
///
/// # Errors
/// Returns an error if the query fails.
pub async fn bingos_ended_with(
    pool: &PgPool,
    kind: RulesetKind,
    ended_after: DateTime<Utc>,
    ended_before: DateTime<Utc>,
) -> Result<Vec<i64>> {
    sqlx::query_scalar(
        "SELECT b.id FROM pvm_bingo.bingos b
         JOIN pvm_bingo.bingo_rulesets r ON r.bingo_id = b.id AND r.kind = $1
         WHERE b.ends_at > $2 AND b.ends_at <= $3
         ORDER BY b.id",
    )
    .bind(kind.as_str())
    .bind(ended_after)
    .bind(ended_before)
    .fetch_all(pool)
    .await
    .context("failed to list ended bingos with a ruleset")
}

/// Switches a ruleset off. Returns whether it was on.
///
/// # Errors
/// Returns an error if the query fails.
pub async fn remove(pool: &PgPool, bingo_id: i64, kind: RulesetKind) -> Result<bool> {
    let done =
        sqlx::query("DELETE FROM pvm_bingo.bingo_rulesets WHERE bingo_id = $1 AND kind = $2")
            .bind(bingo_id)
            .bind(kind.as_str())
            .execute(pool)
            .await
            .with_context(|| format!("failed to remove a ruleset from bingo {bingo_id}"))?;
    Ok(done.rows_affected() == 1)
}
