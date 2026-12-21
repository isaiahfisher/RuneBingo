use std::collections::HashSet;

use anyhow::{Context, Result, bail};
use sqlx::PgPool;

use crate::db::contains_pattern;
use crate::db::items::Item;

/// The set holding every boss pet's unlock item. The wiki import fills it, and the
/// pets-only-on-pet-tiles ruleset reads it to tell which items are pets.
pub const BOSS_PETS_SET: &str = "Boss pets";

/// The ids of the items in [`BOSS_PETS_SET`], or none if that set does not exist.
///
/// # Errors
/// Returns an error if the query fails.
pub async fn pet_item_ids(pool: &PgPool) -> Result<HashSet<i64>> {
    let ids: Vec<i64> = sqlx::query_scalar(
        "SELECT si.item_id FROM pvm_bingo.item_set_items si
         JOIN pvm_bingo.item_sets s ON s.id = si.item_set_id
         WHERE LOWER(s.name) = LOWER($1)",
    )
    .bind(BOSS_PETS_SET)
    .fetch_all(pool)
    .await
    .context("failed to read the boss pet items")?;
    Ok(ids.into_iter().collect())
}

/// An item set with the number of items it holds, as shown in listings.
#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct ItemSetSummary {
    pub id: i64,
    pub name: String,
    pub item_count: i64,
}

/// The result of trying to create an item set.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CreateOutcome {
    Created(i64),
    NameTaken,
}

/// Returns one page of item sets whose names contain `search`, ordered alphabetically.
///
/// Matching ignores case and an empty `search` lists every set. Use [`count`] with the same
/// `search` to work out how many pages there are.
///
/// # Errors
/// Returns an error if the query fails.
pub async fn list(
    pool: &PgPool,
    search: &str,
    limit: i64,
    offset: i64,
) -> Result<Vec<ItemSetSummary>> {
    sqlx::query_as::<_, ItemSetSummary>(
        "SELECT s.id, s.name, COUNT(si.item_id) AS item_count
         FROM pvm_bingo.item_sets s
         LEFT JOIN pvm_bingo.item_set_items si ON si.item_set_id = s.id
         WHERE s.name ILIKE $1
         GROUP BY s.id
         ORDER BY LOWER(s.name), s.id
         LIMIT $2 OFFSET $3",
    )
    .bind(contains_pattern(search))
    .bind(limit)
    .bind(offset)
    .fetch_all(pool)
    .await
    .with_context(|| format!("failed to list item sets for {search:?}"))
}

/// Counts the item sets whose names contain `search`, ignoring case.
///
/// # Errors
/// Returns an error if the query fails.
pub async fn count(pool: &PgPool, search: &str) -> Result<i64> {
    sqlx::query_scalar("SELECT COUNT(*) FROM pvm_bingo.item_sets WHERE name ILIKE $1")
        .bind(contains_pattern(search))
        .fetch_one(pool)
        .await
        .with_context(|| format!("failed to count item sets for {search:?}"))
}

/// Finds an item set by its exact name, ignoring case.
///
/// # Errors
/// Returns an error if the query fails.
pub async fn find_by_name(pool: &PgPool, name: &str) -> Result<Option<ItemSetSummary>> {
    sqlx::query_as::<_, ItemSetSummary>(
        "SELECT s.id, s.name, COUNT(si.item_id) AS item_count
         FROM pvm_bingo.item_sets s
         LEFT JOIN pvm_bingo.item_set_items si ON si.item_set_id = s.id
         WHERE LOWER(s.name) = LOWER($1)
         GROUP BY s.id",
    )
    .bind(name.trim())
    .fetch_optional(pool)
    .await
    .with_context(|| format!("failed to look up item set {name:?}"))
}

/// Returns one page of the items in a set, ordered alphabetically.
///
/// # Errors
/// Returns an error if the query fails.
pub async fn items_in(pool: &PgPool, set_id: i64, limit: i64, offset: i64) -> Result<Vec<Item>> {
    sqlx::query_as::<_, Item>(
        "SELECT i.id, i.name
         FROM pvm_bingo.item_set_items si
         JOIN pvm_bingo.items i ON i.id = si.item_id
         WHERE si.item_set_id = $1
         ORDER BY LOWER(i.name), i.id
         LIMIT $2 OFFSET $3",
    )
    .bind(set_id)
    .bind(limit)
    .bind(offset)
    .fetch_all(pool)
    .await
    .with_context(|| format!("failed to list the items of set {set_id}"))
}

/// Creates an item set holding the given items, unless a set with that name already exists.
///
/// The set and its memberships are written in one transaction, so a set never exists half
/// filled. Repeated ids in `item_ids` are stored once. A name clash (ignoring case) is an
/// expected outcome, not an error.
///
/// # Errors
/// Returns an error if `item_ids` is empty, an id does not belong to an item, or the query fails.
pub async fn create_with_items(
    pool: &PgPool,
    name: &str,
    item_ids: &[i64],
) -> Result<CreateOutcome> {
    if item_ids.is_empty() {
        bail!("an item set needs at least one item");
    }

    let mut transaction = pool
        .begin()
        .await
        .context("failed to start a transaction")?;

    let set_id: Option<i64> = sqlx::query_scalar(
        "INSERT INTO pvm_bingo.item_sets (name) VALUES ($1)
         ON CONFLICT ((LOWER(name))) DO NOTHING
         RETURNING id",
    )
    .bind(name)
    .fetch_optional(&mut *transaction)
    .await
    .with_context(|| format!("failed to create item set {name:?}"))?;

    let Some(set_id) = set_id else {
        return Ok(CreateOutcome::NameTaken);
    };

    sqlx::query(
        "INSERT INTO pvm_bingo.item_set_items (item_set_id, item_id)
         SELECT $1, UNNEST($2::bigint[])
         ON CONFLICT DO NOTHING",
    )
    .bind(set_id)
    .bind(item_ids)
    .execute(&mut *transaction)
    .await
    .with_context(|| format!("failed to add items to item set {name:?}"))?;

    transaction
        .commit()
        .await
        .context("failed to commit the item set")?;

    Ok(CreateOutcome::Created(set_id))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::items::get_or_create;

    async fn items(pool: &PgPool, names: &[&str]) -> Vec<i64> {
        let mut ids = Vec::new();
        for name in names {
            ids.push(get_or_create(pool, name).await.unwrap());
        }
        ids
    }

    async fn created(pool: &PgPool, name: &str, item_ids: &[i64]) -> i64 {
        match create_with_items(pool, name, item_ids).await.unwrap() {
            CreateOutcome::Created(id) => id,
            CreateOutcome::NameTaken => panic!("expected {name:?} to be created"),
        }
    }

    #[sqlx::test]
    async fn create_stores_the_set_and_its_items(pool: PgPool) {
        let ids = items(&pool, &["Bandos hilt", "Armadyl hilt"]).await;

        let set_id = created(&pool, "GWD1 hilts", &ids).await;

        let stored = items_in(&pool, set_id, 25, 0).await.unwrap();
        let names: Vec<&str> = stored.iter().map(|item| item.name.as_str()).collect();
        assert_eq!(names, ["Armadyl hilt", "Bandos hilt"]);
    }

    #[sqlx::test]
    async fn repeated_item_ids_are_stored_once(pool: PgPool) {
        let ids = items(&pool, &["Bandos hilt"]).await;

        let set_id = created(&pool, "Hilts", &[ids[0], ids[0]]).await;

        assert_eq!(items_in(&pool, set_id, 25, 0).await.unwrap().len(), 1);
    }

    #[sqlx::test]
    async fn a_name_clash_is_reported_and_leaves_the_first_set_untouched(pool: PgPool) {
        let ids = items(&pool, &["Bandos hilt", "Armadyl hilt"]).await;
        let first = created(&pool, "GWD1 hilts", &ids[..1]).await;

        let outcome = create_with_items(&pool, "gwd1 HILTS", &ids).await.unwrap();

        assert_eq!(outcome, CreateOutcome::NameTaken);
        assert_eq!(items_in(&pool, first, 25, 0).await.unwrap().len(), 1);
        assert_eq!(count(&pool, "").await.unwrap(), 1);
    }

    #[sqlx::test]
    async fn an_empty_set_is_refused(pool: PgPool) {
        assert!(create_with_items(&pool, "Empty", &[]).await.is_err());
        assert_eq!(count(&pool, "").await.unwrap(), 0);
    }

    #[sqlx::test]
    async fn an_unknown_item_id_rolls_the_whole_set_back(pool: PgPool) {
        let ids = items(&pool, &["Bandos hilt"]).await;

        let result = create_with_items(&pool, "Broken", &[ids[0], 999_999]).await;

        assert!(result.is_err());
        assert_eq!(count(&pool, "").await.unwrap(), 0);
    }

    #[sqlx::test]
    async fn list_reports_item_counts_in_alphabetical_order(pool: PgPool) {
        let ids = items(&pool, &["Bandos hilt", "Armadyl hilt", "Glacor core"]).await;
        created(&pool, "Zeta set", &ids[..1]).await;
        created(&pool, "Alpha set", &ids).await;

        let listed = list(&pool, "", 25, 0).await.unwrap();

        let summary: Vec<(&str, i64)> = listed
            .iter()
            .map(|set| (set.name.as_str(), set.item_count))
            .collect();
        assert_eq!(summary, [("Alpha set", 3), ("Zeta set", 1)]);
    }

    #[sqlx::test]
    async fn list_filters_by_name_and_pages(pool: PgPool) {
        let ids = items(&pool, &["Bandos hilt"]).await;
        for name in ["GWD1 a", "GWD1 b", "GWD1 c", "Other"] {
            created(&pool, name, &ids).await;
        }

        let first = list(&pool, "gwd1", 2, 0).await.unwrap();
        let second = list(&pool, "gwd1", 2, 2).await.unwrap();

        assert_eq!(first.len(), 2);
        assert_eq!(second.len(), 1);
        assert_eq!(count(&pool, "gwd1").await.unwrap(), 3);
    }

    #[sqlx::test]
    async fn find_by_name_ignores_case_and_surrounding_space(pool: PgPool) {
        let ids = items(&pool, &["Bandos hilt"]).await;
        let set_id = created(&pool, "GWD1 hilts", &ids).await;

        let found = find_by_name(&pool, "  gwd1 HILTS ").await.unwrap().unwrap();

        assert_eq!((found.id, found.item_count), (set_id, 1));
        assert!(find_by_name(&pool, "Nope").await.unwrap().is_none());
    }

    #[sqlx::test]
    async fn items_in_pages_through_a_set(pool: PgPool) {
        let ids = items(&pool, &["Item a", "Item b", "Item c"]).await;
        let set_id = created(&pool, "Letters", &ids).await;

        let first = items_in(&pool, set_id, 2, 0).await.unwrap();
        let second = items_in(&pool, set_id, 2, 2).await.unwrap();

        assert_eq!((first.len(), second.len()), (2, 1));
    }
}
