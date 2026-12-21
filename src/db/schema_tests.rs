use sqlx::PgPool;

async fn bingo_with_board(pool: &PgPool, name: &str, rows: i32, columns: i32) -> sqlx::Result<i64> {
    sqlx::query_scalar(
        "INSERT INTO pvm_bingo.bingos (name, guild_id, starts_at, ends_at, board_rows, board_columns)
         VALUES ($1, 1, '2026-12-01T00:00:00Z', '2026-12-08T00:00:00Z', $2, $3) RETURNING id",
    )
    .bind(name)
    .bind(rows)
    .bind(columns)
    .fetch_one(pool)
    .await
}

async fn bingo(pool: &PgPool, name: &str) -> i64 {
    bingo_with_board(pool, name, 3, 3).await.unwrap()
}

async fn item(pool: &PgPool, name: &str) -> i64 {
    sqlx::query_scalar("INSERT INTO pvm_bingo.items (name) VALUES ($1) RETURNING id")
        .bind(name)
        .fetch_one(pool)
        .await
        .unwrap()
}

async fn item_set(pool: &PgPool, name: &str) -> sqlx::Result<i64> {
    sqlx::query_scalar("INSERT INTO pvm_bingo.item_sets (name) VALUES ($1) RETURNING id")
        .bind(name)
        .fetch_one(pool)
        .await
}

async fn add_to_set(pool: &PgPool, set_id: i64, item_id: i64) -> sqlx::Result<()> {
    sqlx::query("INSERT INTO pvm_bingo.item_set_items (item_set_id, item_id) VALUES ($1, $2)")
        .bind(set_id)
        .bind(item_id)
        .execute(pool)
        .await
        .map(|_| ())
}

async fn tile(
    pool: &PgPool,
    bingo_id: i64,
    row: i32,
    col: i32,
    set_id: i64,
    mode: &str,
    count: i32,
) -> sqlx::Result<i64> {
    sqlx::query_scalar(
        "INSERT INTO pvm_bingo.tiles (bingo_id, row, col, item_set_id, count_mode, required_count)
         VALUES ($1, $2, $3, $4, $5, $6) RETURNING id",
    )
    .bind(bingo_id)
    .bind(row)
    .bind(col)
    .bind(set_id)
    .bind(mode)
    .bind(count)
    .fetch_one(pool)
    .await
}

async fn tile_with_targets(
    pool: &PgPool,
    bingo_id: i64,
    cell: (i32, i32),
    item_id: Option<i64>,
    set_id: Option<i64>,
    mode: &str,
    count: i32,
) -> sqlx::Result<i64> {
    sqlx::query_scalar(
        "INSERT INTO pvm_bingo.tiles
             (bingo_id, row, col, item_id, item_set_id, count_mode, required_count)
         VALUES ($1, $2, $3, $4, $5, $6, $7) RETURNING id",
    )
    .bind(bingo_id)
    .bind(cell.0)
    .bind(cell.1)
    .bind(item_id)
    .bind(set_id)
    .bind(mode)
    .bind(count)
    .fetch_one(pool)
    .await
}

async fn tile_item_ids(pool: &PgPool, tile_id: i64) -> Vec<i64> {
    sqlx::query_scalar(
        "SELECT item_id FROM pvm_bingo.tile_items WHERE tile_id = $1 ORDER BY item_id",
    )
    .bind(tile_id)
    .fetch_all(pool)
    .await
    .unwrap()
}

async fn team(pool: &PgPool, bingo_id: i64, name: &str) -> sqlx::Result<i64> {
    sqlx::query_scalar("INSERT INTO pvm_bingo.teams (bingo_id, name) VALUES ($1, $2) RETURNING id")
        .bind(bingo_id)
        .bind(name)
        .fetch_one(pool)
        .await
}

async fn participant_on_team(
    pool: &PgPool,
    discord_id: i64,
    bingo_id: i64,
    team_id: Option<i64>,
) -> sqlx::Result<i64> {
    sqlx::query_scalar(
        "INSERT INTO pvm_bingo.bingo_participants (discord_id, bingo_id, team_id)
         VALUES ($1, $2, $3) RETURNING id",
    )
    .bind(discord_id)
    .bind(bingo_id)
    .bind(team_id)
    .fetch_one(pool)
    .await
}

#[sqlx::test]
async fn boards_can_be_rectangular_and_large(pool: PgPool) {
    assert!(bingo_with_board(&pool, "Wide", 3, 12).await.is_ok());
    assert!(bingo_with_board(&pool, "Huge", 40, 40).await.is_ok());
}

#[sqlx::test]
async fn board_dimensions_must_be_positive(pool: PgPool) {
    assert!(bingo_with_board(&pool, "Zero rows", 0, 3).await.is_err());
    assert!(bingo_with_board(&pool, "Zero columns", 3, 0).await.is_err());
    assert!(bingo_with_board(&pool, "Negative", -1, 3).await.is_err());
}

#[sqlx::test]
async fn item_set_names_are_unique_ignoring_case(pool: PgPool) {
    item_set(&pool, "GWD1 Armour").await.unwrap();
    assert!(item_set(&pool, "gwd1 armour").await.is_err());
    assert!(item_set(&pool, "   ").await.is_err());
}

#[sqlx::test]
async fn an_item_appears_once_per_set_but_can_join_many_sets(pool: PgPool) {
    let helmet = item(&pool, "Example Helmet").await;
    let first = item_set(&pool, "First").await.unwrap();
    let second = item_set(&pool, "Second").await.unwrap();

    add_to_set(&pool, first, helmet).await.unwrap();
    assert!(add_to_set(&pool, first, helmet).await.is_err());
    assert!(add_to_set(&pool, second, helmet).await.is_ok());
}

#[sqlx::test]
async fn deleting_a_set_removes_its_memberships_but_not_its_items(pool: PgPool) {
    let helmet = item(&pool, "Example Helmet").await;
    let set = item_set(&pool, "Armour").await.unwrap();
    add_to_set(&pool, set, helmet).await.unwrap();

    sqlx::query("DELETE FROM pvm_bingo.item_sets WHERE id = $1")
        .bind(set)
        .execute(&pool)
        .await
        .unwrap();

    let memberships: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM pvm_bingo.item_set_items")
        .fetch_one(&pool)
        .await
        .unwrap();
    let items: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM pvm_bingo.items")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!((memberships, items), (0, 1));
}

#[sqlx::test]
async fn an_item_in_a_set_cannot_be_deleted(pool: PgPool) {
    let helmet = item(&pool, "Example Helmet").await;
    let set = item_set(&pool, "Armour").await.unwrap();
    add_to_set(&pool, set, helmet).await.unwrap();

    let result = sqlx::query("DELETE FROM pvm_bingo.items WHERE id = $1")
        .bind(helmet)
        .execute(&pool)
        .await;
    assert!(result.is_err());
}

#[sqlx::test]
async fn tiles_accept_both_count_modes(pool: PgPool) {
    let bingo_id = bingo(&pool, "Tiles").await;
    let set = item_set(&pool, "Armour").await.unwrap();

    assert!(tile(&pool, bingo_id, 0, 0, set, "total", 4).await.is_ok());
    assert!(
        tile(&pool, bingo_id, 0, 1, set, "distinct", 4)
            .await
            .is_ok()
    );
}

#[sqlx::test]
async fn tiles_reject_bad_modes_counts_and_coordinates(pool: PgPool) {
    let bingo_id = bingo(&pool, "Tiles").await;
    let set = item_set(&pool, "Armour").await.unwrap();

    assert!(tile(&pool, bingo_id, 0, 0, set, "any", 1).await.is_err());
    assert!(tile(&pool, bingo_id, 0, 0, set, "total", 0).await.is_err());
    assert!(tile(&pool, bingo_id, -1, 0, set, "total", 1).await.is_err());
    assert!(tile(&pool, bingo_id, 0, -1, set, "total", 1).await.is_err());
}

#[sqlx::test]
async fn a_cell_holds_one_tile_per_bingo(pool: PgPool) {
    let first = bingo(&pool, "First").await;
    let second = bingo(&pool, "Second").await;
    let set = item_set(&pool, "Armour").await.unwrap();

    tile(&pool, first, 1, 1, set, "total", 1).await.unwrap();
    assert!(tile(&pool, first, 1, 1, set, "total", 2).await.is_err());
    assert!(tile(&pool, second, 1, 1, set, "total", 1).await.is_ok());
}

#[sqlx::test]
async fn a_set_used_by_a_tile_cannot_be_deleted(pool: PgPool) {
    let bingo_id = bingo(&pool, "Tiles").await;
    let set = item_set(&pool, "Armour").await.unwrap();
    tile(&pool, bingo_id, 0, 0, set, "total", 1).await.unwrap();

    let result = sqlx::query("DELETE FROM pvm_bingo.item_sets WHERE id = $1")
        .bind(set)
        .execute(&pool)
        .await;
    assert!(result.is_err());
}

#[sqlx::test]
async fn a_bingo_with_tiles_cannot_be_deleted(pool: PgPool) {
    let bingo_id = bingo(&pool, "Tiles").await;
    let set = item_set(&pool, "Armour").await.unwrap();
    tile(&pool, bingo_id, 0, 0, set, "total", 1).await.unwrap();

    let result = sqlx::query("DELETE FROM pvm_bingo.bingos WHERE id = $1")
        .bind(bingo_id)
        .execute(&pool)
        .await;
    assert!(result.is_err());
}

#[sqlx::test]
async fn team_names_are_unique_per_bingo_ignoring_case(pool: PgPool) {
    let first = bingo(&pool, "First").await;
    let second = bingo(&pool, "Second").await;

    team(&pool, first, "Red").await.unwrap();
    assert!(team(&pool, first, "red").await.is_err());
    assert!(team(&pool, second, "Red").await.is_ok());
}

#[sqlx::test]
async fn participants_may_have_no_team(pool: PgPool) {
    let bingo_id = bingo(&pool, "Solo").await;
    assert!(participant_on_team(&pool, 1, bingo_id, None).await.is_ok());
}

#[sqlx::test]
async fn a_participant_can_join_a_team_in_their_own_bingo(pool: PgPool) {
    let bingo_id = bingo(&pool, "Teams").await;
    let red = team(&pool, bingo_id, "Red").await.unwrap();
    assert!(
        participant_on_team(&pool, 1, bingo_id, Some(red))
            .await
            .is_ok()
    );
}

#[sqlx::test]
async fn a_participant_cannot_join_a_team_from_another_bingo(pool: PgPool) {
    let first = bingo(&pool, "First").await;
    let second = bingo(&pool, "Second").await;
    let red = team(&pool, first, "Red").await.unwrap();

    assert!(
        participant_on_team(&pool, 1, second, Some(red))
            .await
            .is_err()
    );
}

#[sqlx::test]
async fn a_team_with_members_cannot_be_deleted(pool: PgPool) {
    let bingo_id = bingo(&pool, "Teams").await;
    let red = team(&pool, bingo_id, "Red").await.unwrap();
    participant_on_team(&pool, 1, bingo_id, Some(red))
        .await
        .unwrap();

    let result = sqlx::query("DELETE FROM pvm_bingo.teams WHERE id = $1")
        .bind(red)
        .execute(&pool)
        .await;
    assert!(result.is_err());
}

#[sqlx::test]
async fn a_tile_can_target_a_single_item_with_a_total_count(pool: PgPool) {
    let bingo_id = bingo(&pool, "Single").await;
    let wand = item(&pool, "Example Wand").await;

    let result = tile_with_targets(&pool, bingo_id, (0, 0), Some(wand), None, "total", 3).await;
    assert!(result.is_ok());
}

#[sqlx::test]
async fn a_single_item_tile_cannot_be_distinct(pool: PgPool) {
    let bingo_id = bingo(&pool, "Single").await;
    let wand = item(&pool, "Example Wand").await;

    let result = tile_with_targets(&pool, bingo_id, (0, 0), Some(wand), None, "distinct", 1).await;
    assert!(result.is_err());
}

#[sqlx::test]
async fn a_tile_needs_exactly_one_target(pool: PgPool) {
    let bingo_id = bingo(&pool, "Targets").await;
    let wand = item(&pool, "Example Wand").await;
    let set = item_set(&pool, "Armour").await.unwrap();

    let neither = tile_with_targets(&pool, bingo_id, (0, 0), None, None, "total", 1).await;
    let both = tile_with_targets(&pool, bingo_id, (0, 1), Some(wand), Some(set), "total", 1).await;
    assert!(neither.is_err());
    assert!(both.is_err());
}

#[sqlx::test]
async fn an_item_used_directly_by_a_tile_cannot_be_deleted(pool: PgPool) {
    let bingo_id = bingo(&pool, "Single").await;
    let wand = item(&pool, "Example Wand").await;
    tile_with_targets(&pool, bingo_id, (0, 0), Some(wand), None, "total", 1)
        .await
        .unwrap();

    let result = sqlx::query("DELETE FROM pvm_bingo.items WHERE id = $1")
        .bind(wand)
        .execute(&pool)
        .await;
    assert!(result.is_err());
}

#[sqlx::test]
async fn the_tile_items_view_expands_direct_and_set_tiles(pool: PgPool) {
    let bingo_id = bingo(&pool, "View").await;
    let wand = item(&pool, "Example Wand").await;
    let helmet = item(&pool, "Example Helmet").await;
    let body = item(&pool, "Example Body").await;
    let set = item_set(&pool, "Armour").await.unwrap();
    add_to_set(&pool, set, helmet).await.unwrap();
    add_to_set(&pool, set, body).await.unwrap();

    let direct = tile_with_targets(&pool, bingo_id, (0, 0), Some(wand), None, "total", 2)
        .await
        .unwrap();
    let grouped = tile_with_targets(&pool, bingo_id, (0, 1), None, Some(set), "distinct", 2)
        .await
        .unwrap();

    assert_eq!(tile_item_ids(&pool, direct).await, vec![wand]);
    assert_eq!(tile_item_ids(&pool, grouped).await, vec![helmet, body]);
}

#[sqlx::test]
async fn the_pet_rule_is_stored_and_pets_come_from_the_boss_pets_set(pool: PgPool) {
    let bingo_id = bingo(&pool, "Pets").await;
    crate::db::rulesets::add(
        &pool,
        bingo_id,
        crate::scoring::rulesets::Ruleset::PetsOnlyOnPetTiles,
        1,
    )
    .await
    .unwrap();
    let pet = item(&pool, "Example pet").await;
    let unique = item(&pool, "Example unique").await;
    let pets = item_set(&pool, "boss pets").await.unwrap();
    let boss = item_set(&pool, "Example boss drops").await.unwrap();
    add_to_set(&pool, pets, pet).await.unwrap();
    add_to_set(&pool, boss, pet).await.unwrap();
    add_to_set(&pool, boss, unique).await.unwrap();

    assert_eq!(
        crate::db::rulesets::list(&pool, bingo_id).await.unwrap(),
        [crate::scoring::rulesets::Ruleset::PetsOnlyOnPetTiles]
    );
    assert_eq!(
        crate::db::item_sets::pet_item_ids(&pool).await.unwrap(),
        [pet].into_iter().collect()
    );
}
