use std::collections::HashMap;

use anyhow::{Context, Result};
use sqlx::PgPool;

/// Every claim made in a bingo, as drop id to tile id.
///
/// # Errors
/// Returns an error if the query fails.
pub async fn for_bingo(pool: &PgPool, bingo_id: i64) -> Result<HashMap<i64, i64>> {
    let rows: Vec<(i64, i64)> = sqlx::query_as(
        "SELECT c.player_drop_id, c.tile_id FROM pvm_bingo.drop_claims c
         JOIN pvm_bingo.tiles t ON t.id = c.tile_id
         WHERE t.bingo_id = $1",
    )
    .bind(bingo_id)
    .fetch_all(pool)
    .await
    .with_context(|| format!("failed to read the claims of bingo {bingo_id}"))?;
    Ok(rows.into_iter().collect())
}

/// Stores claims, each assigning a drop to a tile. A drop already claimed keeps its claim, so a
/// claim can never be changed. Returns how many claims were new.
///
/// `claimed_by` is the Discord id of the person who claimed, or `None` for a claim the bot made by
/// itself.
///
/// # Errors
/// Returns an error if a drop or tile does not exist or the query fails.
pub async fn insert(pool: &PgPool, claims: &[(i64, i64)], claimed_by: Option<i64>) -> Result<u64> {
    if claims.is_empty() {
        return Ok(0);
    }
    let drops: Vec<i64> = claims.iter().map(|(drop, _)| *drop).collect();
    let tiles: Vec<i64> = claims.iter().map(|(_, tile)| *tile).collect();
    let done = sqlx::query(
        "INSERT INTO pvm_bingo.drop_claims (player_drop_id, tile_id, claimed_by)
         SELECT drop_id, tile_id, $3 FROM UNNEST($1::BIGINT[], $2::BIGINT[]) AS c(drop_id, tile_id)
         ON CONFLICT (player_drop_id) DO NOTHING",
    )
    .bind(&drops)
    .bind(&tiles)
    .bind(claimed_by)
    .execute(pool)
    .await
    .with_context(|| format!("failed to store {} claims", claims.len()))?;
    Ok(done.rows_affected())
}
