use anyhow::{Context, Result, bail};
use sqlx::PgPool;

use crate::runescape::events::clean_item_name;

/// Returns the ID of the item with the given name, creating the item if it does not exist.
///
/// The name is run through [`clean_item_name`] first, so "a pair of fleeting boots",
/// "Fleeting boots" and "fleeting boots" all resolve to the same row. Matching is
/// case-insensitive, and the capitalisation of the first spelling ever stored is kept.
///
/// The upsert deliberately rewrites the existing row to its own value on conflict. That makes
/// `RETURNING id` work in a single statement and stays correct when two callers race to create
/// the same item, at the cost of a redundant row write.
///
/// # Errors
/// Returns an error if the name is empty after cleaning or the query fails.
pub async fn get_or_create(pool: &PgPool, raw_name: &str) -> Result<i64> {
    let name = clean_item_name(raw_name);
    if name.is_empty() {
        bail!("item name is empty after cleaning: {raw_name:?}");
    }

    sqlx::query_scalar::<_, i64>(
        "INSERT INTO pvm_bingo.items (name) VALUES ($1)
         ON CONFLICT ((LOWER(name))) DO UPDATE SET name = pvm_bingo.items.name
         RETURNING id",
    )
    .bind(&name)
    .fetch_one(pool)
    .await
    .with_context(|| format!("failed to get or create item {name:?}"))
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

    #[sqlx::test]
    async fn rejects_a_name_that_is_empty_after_cleaning(pool: PgPool) {
        assert!(get_or_create(&pool, "  ").await.is_err());
        assert!(get_or_create(&pool, "").await.is_err());
        assert!(get_or_create(&pool, " . ").await.is_err());
    }
}
