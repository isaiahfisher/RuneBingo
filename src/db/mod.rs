pub mod assets;
pub mod bingos;
pub mod catalog;
pub mod claims;
pub mod count_mode;
pub mod donations;
pub mod drops;
pub mod item_sets;
pub mod items;
pub mod participants;
pub mod payouts;
pub mod relinks;
pub mod rulesets;
pub mod scoring;
pub mod status;
pub mod teams;
pub mod themes;
pub mod tile_art;
pub mod tiles;

#[cfg(test)]
mod schema_tests;

use anyhow::{Context, Result};
use sqlx::{PgPool, postgres::PgPoolOptions};

/// Turns user-typed search text into a `LIKE` pattern that matches names containing it.
///
/// `%`, `_` and the backslash escape character are escaped first, so typing `100%` searches for
/// those characters and does not act as a wildcard. An empty search matches every name.
pub(crate) fn contains_pattern(search: &str) -> String {
    let mut pattern = String::with_capacity(search.len() + 2);
    pattern.push('%');
    for character in search.trim().chars() {
        if matches!(character, '%' | '_' | '\\') {
            pattern.push('\\');
        }
        pattern.push(character);
    }
    pattern.push('%');
    pattern
}

/// Opens a Postgres connection pool for the given database URL.
///
/// # Errors
/// Returns an error if the database is unreachable or the URL is invalid.
pub async fn connect(database_url: &str) -> Result<PgPool> {
    PgPoolOptions::new()
        .max_connections(5)
        .connect(database_url)
        .await
        .context("failed to connect to Postgres")
}

/// Applies any pending SQL migrations from the `migrations/` directory.
///
/// The `sqlx::migrate!` macro embeds the migration files into the binary at compile
/// time, so the deployed executable carries its own schema history.
///
/// # Errors
/// Returns an error if a migration fails to apply; the failing migration is rolled back.
pub async fn migrate(pool: &PgPool) -> Result<()> {
    sqlx::migrate!("./migrations")
        .run(pool)
        .await
        .context("failed to run database migrations")
}

/// Whether a query failed because it violated a unique index or constraint.
///
/// Callers use this to turn a race on a name or link into a normal outcome instead of an error.
pub fn is_unique_violation(error: &sqlx::Error) -> bool {
    matches!(error, sqlx::Error::Database(database) if database.is_unique_violation())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wraps_the_search_in_wildcards() {
        assert_eq!(contains_pattern("hilt"), "%hilt%");
        assert_eq!(contains_pattern("  hilt  "), "%hilt%");
        assert_eq!(contains_pattern(""), "%%");
    }

    #[test]
    fn escapes_like_wildcards_typed_by_the_user() {
        assert_eq!(contains_pattern("100%"), "%100\\%%");
        assert_eq!(contains_pattern("a_b"), "%a\\_b%");
        assert_eq!(contains_pattern("a\\b"), "%a\\\\b%");
    }
}
