use anyhow::{Context, Result};
use sqlx::PgPool;

use crate::db::count_mode::CountMode;
use crate::db::tile_art::{self, ArtPiece};
use crate::db::{contains_pattern, item_sets, items};

/// The SELECT shared by every tile read: a tile with its item name, item set name and set size.
///
/// A macro and not a constant so it can sit inside `concat!`, because sqlx only accepts string
/// literals for queries it checks.
macro_rules! tile_select {
    () => {
        "SELECT t.id, t.row, t.col, t.item_id, i.name AS item_name,
                t.item_set_id, s.name AS set_name,
                (SELECT COUNT(*) FROM pvm_bingo.item_set_items si
                 WHERE si.item_set_id = t.item_set_id) AS set_size,
                t.count_mode, t.required_count, t.label, t.detail, t.art::TEXT AS art
         FROM pvm_bingo.tiles t
         LEFT JOIN pvm_bingo.items i ON i.id = t.item_id
         LEFT JOIN pvm_bingo.item_sets s ON s.id = t.item_set_id"
    };
}

/// What a tile asks the team to collect.
///
/// An item set never changes after it is created, so `size` stays true for as long as a tile
/// points at the set.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target {
    Item { id: i64, name: String },
    Set { id: i64, name: String, size: i64 },
}

impl Target {
    /// The item or item set name as shown to players.
    pub fn name(&self) -> &str {
        match self {
            Target::Item { name, .. } | Target::Set { name, .. } => name,
        }
    }

    /// Whether this is an item set.
    pub fn is_set(&self) -> bool {
        matches!(self, Target::Set { .. })
    }

    /// The `(item_id, item_set_id)` pair as stored, with exactly one side filled.
    pub fn ids(&self) -> (Option<i64>, Option<i64>) {
        match self {
            Target::Item { id, .. } => (Some(*id), None),
            Target::Set { id, .. } => (None, Some(*id)),
        }
    }
}

/// A tile to place or replace on a bingo board. `row` and `column` are zero-based.
///
/// `art` of `None` keeps the art of a tile it replaces when the target stays the same, and
/// otherwise means the default pictures; `Some` sets the art.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewTile {
    pub bingo_id: i64,
    pub row: i32,
    pub column: i32,
    pub item_id: Option<i64>,
    pub item_set_id: Option<i64>,
    pub count_mode: CountMode,
    pub required_count: i32,
    pub label: Option<String>,
    pub detail: Option<String>,
    pub art: Option<Vec<ArtPiece>>,
}

/// A placed tile with its target resolved to a name. `row` and `column` are zero-based.
///
/// `detail` is an optional second line shown under the title. `art` is the pictures chosen for
/// the tile, or `None` for the defaults drawn from its target.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tile {
    pub id: i64,
    pub row: i32,
    pub column: i32,
    pub target: Target,
    pub count_mode: CountMode,
    pub required_count: i32,
    pub label: Option<String>,
    pub detail: Option<String>,
    pub art: Option<Vec<ArtPiece>>,
}

impl Tile {
    /// What the tile is called wherever it is shown: its label, or else the name of its item or
    /// set.
    pub fn name(&self) -> &str {
        self.label.as_deref().unwrap_or(self.target.name())
    }
}

impl NewTile {
    /// Whether the stored tile already has exactly these values. Art left as `None` matches any
    /// stored art, because placing the tile would keep it.
    pub fn matches(&self, tile: &Tile) -> bool {
        let (item_id, item_set_id) = tile.target.ids();
        self.row == tile.row
            && self.column == tile.column
            && self.item_id == item_id
            && self.item_set_id == item_set_id
            && self.count_mode == tile.count_mode
            && self.required_count == tile.required_count
            && self.label == tile.label
            && self.detail == tile.detail
            && (self.art.is_none() || self.art == tile.art)
    }
}

/// Whether placing a tile filled an empty cell or replaced what was there.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlaceOutcome {
    Placed,
    Replaced,
}

/// The result of placing a tile: what happened, and the tile now in the cell.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Placement {
    pub outcome: PlaceOutcome,
    pub tile: Tile,
}

#[derive(sqlx::FromRow)]
struct TileRow {
    id: i64,
    row: i32,
    col: i32,
    item_id: Option<i64>,
    item_name: Option<String>,
    item_set_id: Option<i64>,
    set_name: Option<String>,
    set_size: Option<i64>,
    count_mode: String,
    required_count: i32,
    label: Option<String>,
    detail: Option<String>,
    art: Option<String>,
}

impl TileRow {
    fn into_tile(self) -> Result<Tile> {
        let target = match (
            self.item_id,
            self.item_name,
            self.item_set_id,
            self.set_name,
        ) {
            (Some(id), Some(name), None, None) => Target::Item { id, name },
            (None, None, Some(id), Some(name)) => Target::Set {
                id,
                name,
                size: self.set_size.unwrap_or(0),
            },
            _ => anyhow::bail!("tile {} has no single target", self.id),
        };
        let count_mode = CountMode::from_db(&self.count_mode)
            .with_context(|| format!("tile {} has unknown count mode", self.id))?;
        let art = self
            .art
            .as_deref()
            .map(tile_art::from_json)
            .transpose()
            .with_context(|| format!("tile {} has unreadable art", self.id))?;
        Ok(Tile {
            id: self.id,
            row: self.row,
            column: self.col,
            target,
            count_mode,
            required_count: self.required_count,
            label: self.label,
            detail: self.detail,
            art,
        })
    }
}

/// Finds a single item by name and returns it as a tile target.
///
/// # Errors
/// Returns an error if the query fails.
pub async fn find_item_target(pool: &PgPool, name: &str) -> Result<Option<Target>> {
    Ok(items::find_by_name(pool, name)
        .await?
        .map(|item| Target::Item {
            id: item.id,
            name: item.name,
        }))
}

/// Finds an item set by name and returns it as a tile target.
///
/// # Errors
/// Returns an error if the query fails.
pub async fn find_set_target(pool: &PgPool, name: &str) -> Result<Option<Target>> {
    Ok(item_sets::find_by_name(pool, name)
        .await?
        .map(|set| Target::Set {
            id: set.id,
            name: set.name,
            size: set.item_count,
        }))
}

/// Finds the tile in one cell, if there is one.
///
/// # Errors
/// Returns an error if the query fails or the stored tile has no single target.
pub async fn find(pool: &PgPool, bingo_id: i64, row: i32, column: i32) -> Result<Option<Tile>> {
    sqlx::query_as::<_, TileRow>(concat!(
        tile_select!(),
        " WHERE t.bingo_id = $1 AND t.row = $2 AND t.col = $3"
    ))
    .bind(bingo_id)
    .bind(row)
    .bind(column)
    .fetch_optional(pool)
    .await
    .with_context(|| format!("failed to read tile ({row}, {column}) of bingo {bingo_id}"))?
    .map(TileRow::into_tile)
    .transpose()
}

/// Places a tile in its cell, replacing any tile already there, and returns the stored tile.
///
/// Without art of its own, a replacing tile keeps the cell's art only if it collects the same item
/// or set, so art chosen for one drop never shows on another.
///
/// # Errors
/// Returns an error if the bingo, item or item set does not exist, a table constraint rejects the
/// values, or the query fails.
pub async fn place(pool: &PgPool, tile: &NewTile) -> Result<Placement> {
    let inserted: bool = sqlx::query_scalar(
        "INSERT INTO pvm_bingo.tiles AS t
             (bingo_id, row, col, item_id, item_set_id, count_mode, required_count, label,
              detail, art)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10::JSONB)
         ON CONFLICT (bingo_id, row, col) DO UPDATE SET
             item_id = EXCLUDED.item_id,
             item_set_id = EXCLUDED.item_set_id,
             count_mode = EXCLUDED.count_mode,
             required_count = EXCLUDED.required_count,
             label = EXCLUDED.label,
             detail = EXCLUDED.detail,
             art = COALESCE(
                 EXCLUDED.art,
                 CASE WHEN t.item_id IS NOT DISTINCT FROM EXCLUDED.item_id
                       AND t.item_set_id IS NOT DISTINCT FROM EXCLUDED.item_set_id
                      THEN t.art END)
         RETURNING (xmax = 0)",
    )
    .bind(tile.bingo_id)
    .bind(tile.row)
    .bind(tile.column)
    .bind(tile.item_id)
    .bind(tile.item_set_id)
    .bind(tile.count_mode.as_str())
    .bind(tile.required_count)
    .bind(&tile.label)
    .bind(&tile.detail)
    .bind(tile.art.as_deref().map(tile_art::to_json))
    .fetch_one(pool)
    .await
    .with_context(|| {
        format!(
            "failed to place a tile at ({}, {}) in bingo {}",
            tile.row, tile.column, tile.bingo_id
        )
    })?;

    let stored = find(pool, tile.bingo_id, tile.row, tile.column)
        .await?
        .with_context(|| {
            format!(
                "tile ({}, {}) of bingo {} disappeared right after it was placed",
                tile.row, tile.column, tile.bingo_id
            )
        })?;
    let outcome = if inserted {
        PlaceOutcome::Placed
    } else {
        PlaceOutcome::Replaced
    };
    Ok(Placement {
        outcome,
        tile: stored,
    })
}

/// The result of saving a whole board at once.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlaceAllOutcome {
    Saved(u64),
    BoardNotEmpty,
}

/// Saves a whole board in one transaction, only if the bingo has no tiles yet.
///
/// The bingo's row is locked first, so two imports of the same board cannot both save. Either every
/// tile is stored or none is.
///
/// # Errors
/// Returns an error if the bingo, an item or an item set does not exist, a table constraint
/// rejects a tile, or a query fails.
pub async fn place_all(pool: &PgPool, bingo_id: i64, tiles: &[NewTile]) -> Result<PlaceAllOutcome> {
    let mut transaction = pool
        .begin()
        .await
        .context("failed to start a transaction")?;
    sqlx::query("SELECT 1 FROM pvm_bingo.bingos WHERE id = $1 FOR UPDATE")
        .bind(bingo_id)
        .fetch_one(&mut *transaction)
        .await
        .with_context(|| format!("failed to lock bingo {bingo_id}"))?;
    let has_tiles: bool =
        sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM pvm_bingo.tiles WHERE bingo_id = $1)")
            .bind(bingo_id)
            .fetch_one(&mut *transaction)
            .await
            .with_context(|| format!("failed to check the board of bingo {bingo_id}"))?;
    if has_tiles {
        return Ok(PlaceAllOutcome::BoardNotEmpty);
    }

    for tile in tiles {
        sqlx::query(
            "INSERT INTO pvm_bingo.tiles
                 (bingo_id, row, col, item_id, item_set_id, count_mode, required_count, label,
                  detail, art)
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10::JSONB)",
        )
        .bind(bingo_id)
        .bind(tile.row)
        .bind(tile.column)
        .bind(tile.item_id)
        .bind(tile.item_set_id)
        .bind(tile.count_mode.as_str())
        .bind(tile.required_count)
        .bind(&tile.label)
        .bind(&tile.detail)
        .bind(tile.art.as_deref().map(tile_art::to_json))
        .execute(&mut *transaction)
        .await
        .with_context(|| {
            format!(
                "failed to save a tile at ({}, {}) in bingo {bingo_id}",
                tile.row, tile.column
            )
        })?;
    }
    transaction
        .commit()
        .await
        .context("failed to save the board")?;
    Ok(PlaceAllOutcome::Saved(tiles.len() as u64))
}

/// Returns every tile of a bingo in board order, row by row.
///
/// # Errors
/// Returns an error if the query fails or a stored tile has no single target.
pub async fn all(pool: &PgPool, bingo_id: i64) -> Result<Vec<Tile>> {
    let rows = sqlx::query_as::<_, TileRow>(concat!(
        tile_select!(),
        " WHERE t.bingo_id = $1 ORDER BY t.row, t.col"
    ))
    .bind(bingo_id)
    .fetch_all(pool)
    .await
    .with_context(|| format!("failed to list tiles of bingo {bingo_id}"))?;

    rows.into_iter().map(TileRow::into_tile).collect()
}

/// Sets the art of the tile in one cell, or with `None` goes back to the default pictures.
/// Returns whether the cell holds a tile.
///
/// # Errors
/// Returns an error if the query fails.
pub async fn set_art(
    pool: &PgPool,
    bingo_id: i64,
    row: i32,
    column: i32,
    art: Option<&[ArtPiece]>,
) -> Result<bool> {
    let done = sqlx::query(
        "UPDATE pvm_bingo.tiles SET art = $4::JSONB
         WHERE bingo_id = $1 AND row = $2 AND col = $3",
    )
    .bind(bingo_id)
    .bind(row)
    .bind(column)
    .bind(art.map(tile_art::to_json))
    .execute(pool)
    .await
    .with_context(|| {
        format!("failed to set the art of tile ({row}, {column}) in bingo {bingo_id}")
    })?;
    Ok(done.rows_affected() == 1)
}

/// Empties a cell. Returns whether a tile was there.
///
/// # Errors
/// Returns an error if the query fails.
pub async fn clear(pool: &PgPool, bingo_id: i64, row: i32, column: i32) -> Result<bool> {
    let done =
        sqlx::query("DELETE FROM pvm_bingo.tiles WHERE bingo_id = $1 AND row = $2 AND col = $3")
            .bind(bingo_id)
            .bind(row)
            .bind(column)
            .execute(pool)
            .await
            .with_context(|| {
                format!("failed to clear tile ({row}, {column}) in bingo {bingo_id}")
            })?;
    Ok(done.rows_affected() == 1)
}

#[derive(sqlx::FromRow)]
struct TargetRow {
    is_set: bool,
    id: i64,
    name: String,
    size: i64,
}

/// Returns one page of the items and item sets that can become tiles, ordered by name.
///
/// Matching ignores case and an empty `search` lists everything. A set and an item that share a
/// name list the item first.
///
/// # Errors
/// Returns an error if the query fails.
pub async fn search_targets(
    pool: &PgPool,
    search: &str,
    limit: i64,
    offset: i64,
) -> Result<Vec<Target>> {
    let rows = sqlx::query_as::<_, TargetRow>(
        "SELECT is_set, id, name, size FROM (
             SELECT FALSE AS is_set, i.id, i.name, 0::BIGINT AS size
             FROM pvm_bingo.items i WHERE i.name ILIKE $1
             UNION ALL
             SELECT TRUE, s.id, s.name,
                    (SELECT COUNT(*) FROM pvm_bingo.item_set_items si
                     WHERE si.item_set_id = s.id)
             FROM pvm_bingo.item_sets s WHERE s.name ILIKE $1
         ) AS targets
         ORDER BY LOWER(name), is_set, id
         LIMIT $2 OFFSET $3",
    )
    .bind(contains_pattern(search))
    .bind(limit)
    .bind(offset)
    .fetch_all(pool)
    .await
    .with_context(|| format!("failed to search tile targets for {search:?}"))?;

    Ok(rows
        .into_iter()
        .map(|row| {
            if row.is_set {
                Target::Set {
                    id: row.id,
                    name: row.name,
                    size: row.size,
                }
            } else {
                Target::Item {
                    id: row.id,
                    name: row.name,
                }
            }
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::item_sets;
    use crate::db::items;
    use crate::test_support::insert_bingo;

    fn new_tile(bingo_id: i64, row: i32, column: i32, item_id: i64) -> NewTile {
        NewTile {
            bingo_id,
            row,
            column,
            item_id: Some(item_id),
            item_set_id: None,
            count_mode: CountMode::Total,
            required_count: 1,
            label: None,
            detail: None,
            art: None,
        }
    }

    async fn set_of(pool: &PgPool, name: &str, item_names: &[&str]) -> i64 {
        let mut ids = Vec::new();
        for item in item_names {
            ids.push(items::get_or_create(pool, item).await.unwrap());
        }
        match item_sets::create_with_items(pool, name, &ids)
            .await
            .unwrap()
        {
            item_sets::CreateOutcome::Created(id) => id,
            item_sets::CreateOutcome::NameTaken => panic!("set name was free"),
        }
    }

    #[sqlx::test]
    async fn placing_in_an_empty_cell_places_and_again_replaces(pool: PgPool) {
        let bingo = insert_bingo(&pool, "Winter").await;
        let first = items::get_or_create(&pool, "Bandos hilt").await.unwrap();
        let second = items::get_or_create(&pool, "Armadyl hilt").await.unwrap();

        let placed = place(&pool, &new_tile(bingo, 0, 1, first)).await.unwrap();
        let replaced = place(&pool, &new_tile(bingo, 0, 1, second)).await.unwrap();

        assert_eq!(placed.outcome, PlaceOutcome::Placed);
        assert_eq!(placed.tile.target.name(), "Bandos hilt");
        assert_eq!(replaced.outcome, PlaceOutcome::Replaced);
        assert_eq!(replaced.tile.id, placed.tile.id);
        assert_eq!(replaced.tile.target.name(), "Armadyl hilt");
        let tiles = all(&pool, bingo).await.unwrap();
        assert_eq!(tiles.len(), 1);
        assert_eq!(tiles[0].target.name(), "Armadyl hilt");
    }

    #[sqlx::test]
    async fn tiles_list_in_board_order_with_set_sizes(pool: PgPool) {
        let bingo = insert_bingo(&pool, "Winter").await;
        let item = items::get_or_create(&pool, "Bandos hilt").await.unwrap();
        let set = set_of(&pool, "Hilts", &["Bandos hilt", "Armadyl hilt"]).await;
        place(&pool, &new_tile(bingo, 1, 0, item)).await.unwrap();
        let mut from_set = new_tile(bingo, 0, 2, item);
        from_set.item_id = None;
        from_set.item_set_id = Some(set);
        from_set.count_mode = CountMode::Distinct;
        from_set.required_count = 2;
        from_set.label = Some("Both hilts".to_string());
        place(&pool, &from_set).await.unwrap();

        let tiles = all(&pool, bingo).await.unwrap();

        assert_eq!((tiles[0].row, tiles[0].column), (0, 2));
        assert_eq!(
            tiles[0].target,
            Target::Set {
                id: set,
                name: "Hilts".to_string(),
                size: 2
            }
        );
        assert_eq!(tiles[0].count_mode, CountMode::Distinct);
        assert_eq!(tiles[0].label.as_deref(), Some("Both hilts"));
        assert_eq!((tiles[1].row, tiles[1].column), (1, 0));
    }

    #[sqlx::test]
    async fn tiles_are_scoped_to_their_bingo(pool: PgPool) {
        let winter = insert_bingo(&pool, "Winter").await;
        let spring = insert_bingo(&pool, "Spring").await;
        let item = items::get_or_create(&pool, "Bandos hilt").await.unwrap();
        place(&pool, &new_tile(winter, 0, 0, item)).await.unwrap();

        assert_eq!(all(&pool, winter).await.unwrap().len(), 1);
        assert_eq!(all(&pool, spring).await.unwrap().len(), 0);
    }

    #[sqlx::test]
    async fn targets_are_found_by_name_ignoring_case(pool: PgPool) {
        let item = items::get_or_create(&pool, "Bandos hilt").await.unwrap();
        let set = set_of(&pool, "Hilts", &["Bandos hilt", "Armadyl hilt"]).await;

        assert_eq!(
            find_item_target(&pool, "bandos HILT").await.unwrap(),
            Some(Target::Item {
                id: item,
                name: "Bandos hilt".to_string()
            })
        );
        assert_eq!(
            find_set_target(&pool, "hilts").await.unwrap(),
            Some(Target::Set {
                id: set,
                name: "Hilts".to_string(),
                size: 2
            })
        );
        assert_eq!(find_item_target(&pool, "Nothing").await.unwrap(), None);
        assert_eq!(find_set_target(&pool, "Nothing").await.unwrap(), None);
    }

    #[test]
    fn a_target_reports_which_id_column_it_fills() {
        let item = Target::Item {
            id: 1,
            name: "a".to_string(),
        };
        let set = Target::Set {
            id: 2,
            name: "b".to_string(),
            size: 3,
        };

        assert_eq!(item.ids(), (Some(1), None));
        assert_eq!(set.ids(), (None, Some(2)));
    }

    #[sqlx::test]
    async fn clearing_empties_one_cell_of_one_bingo(pool: PgPool) {
        let bingo = insert_bingo(&pool, "Winter").await;
        let other = insert_bingo(&pool, "Spring").await;
        let item = items::get_or_create(&pool, "Bandos hilt").await.unwrap();
        place(&pool, &new_tile(bingo, 0, 0, item)).await.unwrap();
        place(&pool, &new_tile(bingo, 0, 1, item)).await.unwrap();
        place(&pool, &new_tile(other, 0, 0, item)).await.unwrap();

        assert!(clear(&pool, bingo, 0, 0).await.unwrap());
        assert!(!clear(&pool, bingo, 0, 0).await.unwrap());

        assert_eq!(all(&pool, bingo).await.unwrap().len(), 1);
        assert_eq!(all(&pool, other).await.unwrap().len(), 1);
    }

    #[sqlx::test]
    async fn targets_search_items_and_sets_together_by_name(pool: PgPool) {
        set_of(&pool, "Hilts", &["Bandos hilt", "Armadyl hilt"]).await;

        let all_targets = search_targets(&pool, "", 10, 0).await.unwrap();
        let names: Vec<&str> = all_targets.iter().map(Target::name).collect();
        let hilts = search_targets(&pool, "HILT", 10, 0).await.unwrap();
        let page = search_targets(&pool, "", 1, 1).await.unwrap();

        assert_eq!(names, ["Armadyl hilt", "Bandos hilt", "Hilts"]);
        assert!(all_targets[2].is_set());
        assert_eq!(hilts.len(), 3);
        assert_eq!(page[0].name(), "Bandos hilt");
        assert!(
            search_targets(&pool, "zzz", 10, 0)
                .await
                .unwrap()
                .is_empty()
        );
    }

    #[sqlx::test]
    async fn a_set_found_by_search_carries_its_size(pool: PgPool) {
        let id = set_of(&pool, "Hilts", &["Bandos hilt", "Armadyl hilt"]).await;

        let found = search_targets(&pool, "Hilts", 10, 0).await.unwrap();

        assert_eq!(
            found.last(),
            Some(&Target::Set {
                id,
                name: "Hilts".to_string(),
                size: 2
            })
        );
    }

    #[test]
    fn a_new_tile_matches_only_a_stored_tile_with_the_same_values() {
        let new = new_tile(1, 0, 0, 5);
        let mut stored = Tile {
            id: 1,
            row: 0,
            column: 0,
            target: Target::Item {
                id: 5,
                name: "a".to_string(),
            },
            count_mode: CountMode::Total,
            required_count: 1,
            label: None,
            detail: None,
            art: Some(vec![ArtPiece::Icon("a".to_string())]),
        };

        assert!(new.matches(&stored));
        stored.required_count = 2;
        assert!(!new.matches(&stored));
    }
}
