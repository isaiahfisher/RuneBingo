pub mod bingos;
pub mod drops;
pub mod items;

#[cfg(test)]
mod schema_tests;

use anyhow::{Context, Result};
use sqlx::{PgPool, postgres::PgPoolOptions};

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
