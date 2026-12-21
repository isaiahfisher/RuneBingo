use std::collections::{HashMap, HashSet};

use anyhow::{Context, Result};
use chrono::{DateTime, Utc};
use sqlx::PgPool;

use crate::db::bingos::Bingo;
use crate::db::{claims, item_sets, rulesets, tiles};
use crate::scoring::rulesets::Ruleset;
use crate::scoring::{Board, BoardTile, RecordedDrop, ScoringInput, TeamInfo};

#[derive(sqlx::FromRow)]
struct DropRow {
    id: i64,
    participant_id: i64,
    discord_id: i64,
    runescape_name: Option<String>,
    team_id: Option<i64>,
    item_id: i64,
    item_name: String,
    occurred_at: DateTime<Utc>,
    added_by: Option<i64>,
}

/// Loads everything needed to score a bingo: its board with the items each tile counts, its teams
/// by name, every recorded drop of its players oldest first, its rulesets and its claims.
///
/// Drops of removed players are included, because drops recorded before a removal still count.
/// Drops an admin removed are left out. With [`Ruleset::PetsOnlyOnPetTiles`] on, the board's set
/// tiles already have the boss pets taken out, so every use of the board follows the rule. A player with no linked name is shown by their Discord
/// mention.
///
/// # Errors
/// Returns an error if a query fails or a stored tile has no single target.
pub async fn load(pool: &PgPool, bingo: &Bingo) -> Result<ScoringInput> {
    let placed = tiles::all(pool, bingo.id).await?;
    let tile_items: Vec<(i64, i64)> = sqlx::query_as(
        "SELECT ti.tile_id, ti.item_id FROM pvm_bingo.tile_items ti
         JOIN pvm_bingo.tiles t ON t.id = ti.tile_id
         WHERE t.bingo_id = $1",
    )
    .bind(bingo.id)
    .fetch_all(pool)
    .await
    .with_context(|| format!("failed to read the tile items of bingo {}", bingo.id))?;
    let mut items_by_tile: HashMap<i64, HashSet<i64>> = HashMap::new();
    for (tile_id, item_id) in tile_items {
        items_by_tile.entry(tile_id).or_default().insert(item_id);
    }

    let teams: Vec<(i64, String)> = sqlx::query_as(
        "SELECT id, name FROM pvm_bingo.teams WHERE bingo_id = $1 ORDER BY LOWER(name), id",
    )
    .bind(bingo.id)
    .fetch_all(pool)
    .await
    .with_context(|| format!("failed to read the teams of bingo {}", bingo.id))?;

    let drops = sqlx::query_as::<_, DropRow>(
        "SELECT d.id, d.participant_id, p.discord_id, p.runescape_name, p.team_id,
                d.item_id, i.name AS item_name, d.occurred_at, d.added_by
         FROM pvm_bingo.player_drops d
         JOIN pvm_bingo.bingo_participants p ON p.id = d.participant_id
         JOIN pvm_bingo.items i ON i.id = d.item_id
         WHERE p.bingo_id = $1 AND d.removed_at IS NULL
         ORDER BY d.occurred_at, d.id",
    )
    .bind(bingo.id)
    .fetch_all(pool)
    .await
    .with_context(|| format!("failed to read the drops of bingo {}", bingo.id))?;

    let rulesets = rulesets::list(pool, bingo.id).await?;
    let mut board = Board {
        rows: bingo.board_rows,
        columns: bingo.board_columns,
        tiles: placed
            .into_iter()
            .map(|tile| BoardTile {
                items: items_by_tile.remove(&tile.id).unwrap_or_default(),
                tile,
            })
            .collect(),
    };
    if rulesets.contains(&Ruleset::PetsOnlyOnPetTiles) {
        board.exclude_pets(&item_sets::pet_item_ids(pool).await?);
    }

    Ok(ScoringInput {
        board,
        teams: teams
            .into_iter()
            .map(|(id, name)| TeamInfo { id, name })
            .collect(),
        drops: drops
            .into_iter()
            .map(|row| RecordedDrop {
                id: row.id,
                participant_id: row.participant_id,
                player: row
                    .runescape_name
                    .unwrap_or_else(|| format!("<@{}>", row.discord_id)),
                team_id: row.team_id,
                item_id: row.item_id,
                item_name: row.item_name,
                occurred_at: row.occurred_at,
                added_by: row.added_by,
            })
            .collect(),
        rulesets,
        claims: claims::for_bingo(pool, bingo.id).await?,
    })
}
