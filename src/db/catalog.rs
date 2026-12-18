use anyhow::{Context, Result};
use sqlx::PgPool;

/// An item as the board editor's drop picker lists it, with its Adventurer's Log spelling where
/// that differs from its name.
#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct CatalogItem {
    pub id: i64,
    pub name: String,
    pub api_name: Option<String>,
}

/// An item set with the ids of its items, ordered by item name ignoring case.
#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct CatalogSet {
    pub id: i64,
    pub name: String,
    pub item_ids: Vec<i64>,
}

/// Every item and item set, each ordered by name ignoring case.
///
/// The whole catalog is a few hundred rows, so the board editor loads it once when it opens and
/// answers every menu press from memory instead of querying the database.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Catalog {
    pub items: Vec<CatalogItem>,
    pub sets: Vec<CatalogSet>,
}

/// Loads every item and every item set with its members.
///
/// # Errors
/// Returns an error if either query fails.
pub async fn load(pool: &PgPool) -> Result<Catalog> {
    let items = sqlx::query_as::<_, CatalogItem>(
        "SELECT id, name, api_name FROM pvm_bingo.items ORDER BY LOWER(name), id",
    )
    .fetch_all(pool)
    .await
    .context("failed to load the item catalog")?;

    let sets = sqlx::query_as::<_, CatalogSet>(
        "SELECT s.id, s.name,
                COALESCE(
                    ARRAY_AGG(i.id ORDER BY LOWER(i.name), i.id) FILTER (WHERE i.id IS NOT NULL),
                    '{}'::BIGINT[]
                ) AS item_ids
         FROM pvm_bingo.item_sets s
         LEFT JOIN pvm_bingo.item_set_items si ON si.item_set_id = s.id
         LEFT JOIN pvm_bingo.items i ON i.id = si.item_id
         GROUP BY s.id, s.name
         ORDER BY LOWER(s.name), s.id",
    )
    .fetch_all(pool)
    .await
    .context("failed to load the item set catalog")?;

    Ok(Catalog { items, sets })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::item_sets;
    use crate::db::items;

    #[sqlx::test]
    async fn the_catalog_lists_items_and_sets_by_name_with_their_members(pool: PgPool) {
        let bandos = items::get_or_create(&pool, "Bandos hilt").await.unwrap();
        let armadyl = items::get_or_create(&pool, "armadyl hilt").await.unwrap();
        items::get_or_create(&pool, "Zamorak hilt").await.unwrap();
        item_sets::create_with_items(&pool, "Hilts", &[bandos, armadyl])
            .await
            .unwrap();

        let catalog = load(&pool).await.unwrap();

        let names: Vec<&str> = catalog
            .items
            .iter()
            .map(|item| item.name.as_str())
            .collect();
        assert_eq!(names, ["armadyl hilt", "Bandos hilt", "Zamorak hilt"]);
        assert_eq!(catalog.sets.len(), 1);
        assert_eq!(catalog.sets[0].name, "Hilts");
        assert_eq!(catalog.sets[0].item_ids, [armadyl, bandos]);
    }

    #[sqlx::test]
    async fn an_empty_database_gives_an_empty_catalog(pool: PgPool) {
        assert_eq!(load(&pool).await.unwrap(), Catalog::default());
    }
}
