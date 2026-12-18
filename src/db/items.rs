use anyhow::{Context, Result};
use sqlx::PgPool;

use crate::db::contains_pattern;
use crate::runescape::events::clean_item_name;

/// Returns the ID of the item with the given name, creating the item if it does not exist.
///
/// The name is run through [`clean_item_name`] first, so "a pair of fleeting boots",
/// "Fleeting boots" and "fleeting boots" all resolve to the same row. Matching is
/// case-insensitive, and the capitalisation of the first spelling ever stored is kept.
///
/// An existing item also matches when the name equals its `api_name`, the spelling the
/// Adventurer's Log uses where it differs from the wiki, such as "Devourer's armguard" for
/// "Devourer's Guard". A match on `name` wins over a match on `api_name`, and the lowest ID wins
/// among several items sharing one `api_name`. A new item is created only when nothing matches.
///
/// The insert deliberately rewrites the existing row to its own value on conflict. That makes
/// `RETURNING id` work in a single statement and stays correct when two callers race to create
/// the same item, at the cost of a redundant row write.
///
/// Only tests create items this way, to set up data. The bot itself never creates an item from a
/// drop: items come from the wiki seed, and unmatched drop names are only logged.
///
/// # Errors
/// Returns an error if the name is empty after cleaning or the query fails.
#[cfg(test)]
pub async fn get_or_create(pool: &PgPool, raw_name: &str) -> Result<i64> {
    let name = clean_item_name(raw_name);
    if name.is_empty() {
        anyhow::bail!("item name is empty after cleaning: {raw_name:?}");
    }

    sqlx::query_scalar::<_, i64>(
        "WITH found AS (
             SELECT id FROM pvm_bingo.items
             WHERE LOWER(name) = LOWER($1) OR LOWER(api_name) = LOWER($1)
             ORDER BY LOWER(name) = LOWER($1) DESC, id
             LIMIT 1
         ), inserted AS (
             INSERT INTO pvm_bingo.items (name)
             SELECT $1 WHERE NOT EXISTS (SELECT 1 FROM found)
             ON CONFLICT ((LOWER(name))) DO UPDATE SET name = pvm_bingo.items.name
             RETURNING id
         )
         SELECT id FROM found
         UNION ALL
         SELECT id FROM inserted",
    )
    .bind(&name)
    .fetch_one(pool)
    .await
    .with_context(|| format!("failed to get or create item {name:?}"))
}

/// Finds an item by its name or its `api_name`, ignoring case, after cleaning the name like
/// [`get_or_create`], which also decides between several matches the same way.
///
/// # Errors
/// Returns an error if the query fails.
pub async fn find_by_name(pool: &PgPool, raw_name: &str) -> Result<Option<Item>> {
    let name = clean_item_name(raw_name);
    sqlx::query_as::<_, Item>(
        "SELECT id, name FROM pvm_bingo.items
         WHERE LOWER(name) = LOWER($1) OR LOWER(api_name) = LOWER($1)
         ORDER BY LOWER(name) = LOWER($1) DESC, id
         LIMIT 1",
    )
    .bind(&name)
    .fetch_optional(pool)
    .await
    .with_context(|| format!("failed to look up item {name:?}"))
}

/// An item as stored in the database.
#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct Item {
    pub id: i64,
    pub name: String,
}

/// Returns one page of items whose names contain `search`, ordered alphabetically.
///
/// Matching ignores case, and an empty `search` lists every item. Use [`count_matching`] with
/// the same `search` to work out how many pages there are.
///
/// # Errors
/// Returns an error if the query fails.
pub async fn search(pool: &PgPool, search: &str, limit: i64, offset: i64) -> Result<Vec<Item>> {
    sqlx::query_as::<_, Item>(
        "SELECT id, name FROM pvm_bingo.items
         WHERE name ILIKE $1
         ORDER BY LOWER(name), id
         LIMIT $2 OFFSET $3",
    )
    .bind(contains_pattern(search))
    .bind(limit)
    .bind(offset)
    .fetch_all(pool)
    .await
    .with_context(|| format!("failed to search items for {search:?}"))
}

/// Looks up stored items for drop names, without creating any.
///
/// Each name is matched against an item's `name` first and its `api_name` second, ignoring case,
/// as [`find_by_name`] does. The result maps each matched name, lowercased, to the item's id;
/// names that match nothing are left out.
///
/// # Errors
/// Returns an error if the query fails.
pub async fn ids_by_name(
    pool: &PgPool,
    names: &[String],
) -> Result<std::collections::HashMap<String, i64>> {
    if names.is_empty() {
        return Ok(std::collections::HashMap::new());
    }
    let rows: Vec<(String, i64)> = sqlx::query_as(
        "SELECT wanted.name, found.id
         FROM UNNEST($1::TEXT[]) AS wanted(name)
         CROSS JOIN LATERAL (
             SELECT i.id FROM pvm_bingo.items i
             WHERE LOWER(i.name) = LOWER(wanted.name) OR LOWER(i.api_name) = LOWER(wanted.name)
             ORDER BY (LOWER(i.name) = LOWER(wanted.name)) DESC, i.id
             LIMIT 1
         ) AS found",
    )
    .bind(names)
    .fetch_all(pool)
    .await
    .context("failed to look up items for drop names")?;
    Ok(rows
        .into_iter()
        .map(|(name, id)| (name.to_lowercase(), id))
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn stored_name(pool: &PgPool, id: i64) -> String {
        sqlx::query_scalar("SELECT name FROM pvm_bingo.items WHERE id = $1")
            .bind(id)
            .fetch_one(pool)
            .await
            .unwrap()
    }

    #[sqlx::test]
    async fn creates_an_item_once(pool: PgPool) {
        let first = get_or_create(&pool, "Glacor core").await.unwrap();
        let second = get_or_create(&pool, "Glacor core").await.unwrap();

        assert_eq!(first, second);
    }

    #[sqlx::test]
    async fn different_names_get_different_ids(pool: PgPool) {
        let core = get_or_create(&pool, "Glacor core").await.unwrap();
        let hilt = get_or_create(&pool, "Zamorak hilt").await.unwrap();

        assert_ne!(core, hilt);
    }

    #[sqlx::test]
    async fn spelling_variants_resolve_to_one_item(pool: PgPool) {
        let plain = get_or_create(&pool, "Fleeting boots").await.unwrap();
        let article = get_or_create(&pool, "a pair of fleeting boots")
            .await
            .unwrap();
        let shouting = get_or_create(&pool, "FLEETING BOOTS.").await.unwrap();

        assert_eq!(plain, article);
        assert_eq!(plain, shouting);
    }

    #[sqlx::test]
    async fn keeps_the_first_seen_capitalisation(pool: PgPool) {
        let id = get_or_create(&pool, "Fleeting boots").await.unwrap();
        get_or_create(&pool, "fleeting boots").await.unwrap();

        assert_eq!(stored_name(&pool, id).await, "Fleeting boots");
    }

    async fn insert_with_api_name(pool: &PgPool, name: &str, api_name: &str) -> i64 {
        sqlx::query_scalar(
            "INSERT INTO pvm_bingo.items (name, api_name) VALUES ($1, $2) RETURNING id",
        )
        .bind(name)
        .bind(api_name)
        .fetch_one(pool)
        .await
        .unwrap()
    }

    async fn item_count(pool: &PgPool) -> i64 {
        sqlx::query_scalar("SELECT COUNT(*) FROM pvm_bingo.items")
            .fetch_one(pool)
            .await
            .unwrap()
    }

    #[sqlx::test]
    async fn an_api_name_resolves_to_the_wiki_item_without_creating_one(pool: PgPool) {
        let guard = insert_with_api_name(&pool, "Devourer's Guard", "Devourer's armguard").await;

        let resolved = get_or_create(&pool, "a devourer's armguard").await.unwrap();

        assert_eq!(resolved, guard);
        assert_eq!(item_count(&pool).await, 1);
    }

    #[sqlx::test]
    async fn a_name_match_wins_over_an_api_name_match(pool: PgPool) {
        insert_with_api_name(&pool, "Warrior ring", "Warriors' ring").await;
        let exact = insert_with_api_name(&pool, "Warriors' ring", "Something else").await;

        assert_eq!(get_or_create(&pool, "Warriors' ring").await.unwrap(), exact);
    }

    #[sqlx::test]
    async fn find_by_name_matches_an_api_name(pool: PgPool) {
        let ring = insert_with_api_name(&pool, "Warrior ring", "Warriors' ring").await;

        let found = find_by_name(&pool, "warriors' ring")
            .await
            .unwrap()
            .unwrap();

        assert_eq!(found.id, ring);
        assert_eq!(found.name, "Warrior ring");
    }

    #[sqlx::test]
    async fn an_api_name_must_be_trimmed_and_not_empty(pool: PgPool) {
        let id = get_or_create(&pool, "Glacor core").await.unwrap();
        let set = |value: &'static str| {
            sqlx::query("UPDATE pvm_bingo.items SET api_name = $1 WHERE id = $2")
                .bind(value)
                .bind(id)
                .execute(&pool)
        };

        assert!(set("Glacor core").await.is_ok());
        assert!(set("").await.is_err());
        assert!(set(" Glacor core").await.is_err());
    }

    #[sqlx::test]
    async fn rejects_a_name_that_is_empty_after_cleaning(pool: PgPool) {
        assert!(get_or_create(&pool, "  ").await.is_err());
        assert!(get_or_create(&pool, "").await.is_err());
        assert!(get_or_create(&pool, " . ").await.is_err());
    }

    async fn set_emoji_id(
        pool: &PgPool,
        id: i64,
        emoji_id: Option<i64>,
    ) -> Result<(), sqlx::Error> {
        sqlx::query("UPDATE pvm_bingo.items SET emoji_id = $1 WHERE id = $2")
            .bind(emoji_id)
            .bind(id)
            .execute(pool)
            .await
            .map(|_| ())
    }

    async fn stored_emoji_id(pool: &PgPool, id: i64) -> Option<i64> {
        sqlx::query_scalar("SELECT emoji_id FROM pvm_bingo.items WHERE id = $1")
            .bind(id)
            .fetch_one(pool)
            .await
            .unwrap()
    }

    #[sqlx::test]
    async fn a_new_item_has_no_emoji(pool: PgPool) {
        let id = get_or_create(&pool, "Glacor core").await.unwrap();

        assert_eq!(stored_emoji_id(&pool, id).await, None);
    }

    #[sqlx::test]
    async fn seeing_an_item_again_keeps_its_emoji_id(pool: PgPool) {
        let id = get_or_create(&pool, "Glacor core").await.unwrap();
        set_emoji_id(&pool, id, Some(1_234_567_890_123_456_789))
            .await
            .unwrap();

        get_or_create(&pool, "a glacor core").await.unwrap();

        assert_eq!(
            stored_emoji_id(&pool, id).await,
            Some(1_234_567_890_123_456_789)
        );
    }

    #[sqlx::test]
    async fn only_positive_emoji_ids_are_accepted(pool: PgPool) {
        let id = get_or_create(&pool, "Glacor core").await.unwrap();

        assert!(set_emoji_id(&pool, id, Some(1)).await.is_ok());
        assert!(set_emoji_id(&pool, id, None).await.is_ok());
        assert!(set_emoji_id(&pool, id, Some(0)).await.is_err());
        assert!(set_emoji_id(&pool, id, Some(-5)).await.is_err());
    }
    async fn seed(pool: &PgPool, names: &[&str]) {
        for name in names {
            get_or_create(pool, name).await.unwrap();
        }
    }

    fn names(items: &[Item]) -> Vec<&str> {
        items.iter().map(|item| item.name.as_str()).collect()
    }

    #[sqlx::test]
    async fn search_matches_substrings_ignoring_case_in_alphabetical_order(pool: PgPool) {
        seed(
            &pool,
            &["Zamorak hilt", "Bandos hilt", "Armadyl hilt", "Glacor core"],
        )
        .await;

        let found = search(&pool, "HILT", 25, 0).await.unwrap();

        assert_eq!(
            names(&found),
            ["Armadyl hilt", "Bandos hilt", "Zamorak hilt"]
        );
    }

    #[sqlx::test]
    async fn an_empty_search_lists_everything(pool: PgPool) {
        seed(&pool, &["Bandos hilt", "Glacor core"]).await;

        assert_eq!(search(&pool, "", 25, 0).await.unwrap().len(), 2);
    }

    #[sqlx::test]
    async fn search_pages_with_limit_and_offset(pool: PgPool) {
        seed(&pool, &["Item a", "Item b", "Item c", "Item d", "Item e"]).await;

        let first = search(&pool, "item", 2, 0).await.unwrap();
        let second = search(&pool, "item", 2, 2).await.unwrap();
        let last = search(&pool, "item", 2, 4).await.unwrap();

        assert_eq!(names(&first), ["Item a", "Item b"]);
        assert_eq!(names(&second), ["Item c", "Item d"]);
        assert_eq!(names(&last), ["Item e"]);
    }

    #[sqlx::test]
    async fn typed_wildcards_are_searched_literally(pool: PgPool) {
        seed(&pool, &["Plain item", "100% item"]).await;

        let found = search(&pool, "%", 25, 0).await.unwrap();

        assert_eq!(names(&found), ["100% item"]);
    }
}
