use anyhow::{Context, Result};
use sqlx::PgPool;

use crate::db::contains_pattern;

/// The most themes one server may keep, besides the global ones.
pub const SERVER_THEMES: i64 = 25;

/// A theme: global when `guild_id` is `None`, otherwise one server's. `settings` is its JSON.
#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct ThemeRow {
    pub id: i64,
    pub guild_id: Option<i64>,
    pub name: String,
    pub settings: String,
}

impl ThemeRow {
    /// Whether every server can use the theme, as opposed to one server's own.
    pub fn is_global(&self) -> bool {
        self.guild_id.is_none()
    }
}

/// What saving a server theme did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SaveOutcome {
    Created,
    Replaced,
    TooMany,
}

/// The global themes and a server's own, global first, each by name.
///
/// # Errors
/// Returns an error if the query fails.
pub async fn list(pool: &PgPool, guild_id: i64) -> Result<Vec<ThemeRow>> {
    sqlx::query_as::<_, ThemeRow>(
        "SELECT id, guild_id, name, settings::TEXT AS settings FROM pvm_bingo.themes
         WHERE guild_id IS NULL OR guild_id = $1
         ORDER BY guild_id IS NOT NULL, LOWER(name)",
    )
    .bind(guild_id)
    .fetch_all(pool)
    .await
    .with_context(|| format!("failed to list themes of guild {guild_id}"))
}

/// The names of the themes a server can use that contain `search`, for suggestions.
///
/// # Errors
/// Returns an error if the query fails.
pub async fn search_names(
    pool: &PgPool,
    guild_id: i64,
    search: &str,
    own_only: bool,
    limit: i64,
) -> Result<Vec<String>> {
    sqlx::query_scalar(
        "SELECT name FROM pvm_bingo.themes
         WHERE (guild_id = $1 OR (guild_id IS NULL AND NOT $2)) AND name ILIKE $3
         ORDER BY guild_id IS NOT NULL, LOWER(name) LIMIT $4",
    )
    .bind(guild_id)
    .bind(own_only)
    .bind(contains_pattern(search))
    .bind(limit)
    .fetch_all(pool)
    .await
    .with_context(|| format!("failed to search themes of guild {guild_id}"))
}

/// Finds a theme a server can use by name, ignoring case: its own first, then a global one.
///
/// # Errors
/// Returns an error if the query fails.
pub async fn find(pool: &PgPool, guild_id: i64, name: &str) -> Result<Option<ThemeRow>> {
    sqlx::query_as::<_, ThemeRow>(
        "SELECT id, guild_id, name, settings::TEXT AS settings FROM pvm_bingo.themes
         WHERE (guild_id = $1 OR guild_id IS NULL) AND LOWER(name) = LOWER($2)
         ORDER BY guild_id IS NULL
         LIMIT 1",
    )
    .bind(guild_id)
    .bind(name.trim())
    .fetch_optional(pool)
    .await
    .with_context(|| format!("failed to find theme {name:?} of guild {guild_id}"))
}

/// The theme a bingo uses, or `None` for the default look.
///
/// # Errors
/// Returns an error if the query fails.
pub async fn for_bingo(pool: &PgPool, bingo_id: i64) -> Result<Option<ThemeRow>> {
    sqlx::query_as::<_, ThemeRow>(
        "SELECT t.id, t.guild_id, t.name, t.settings::TEXT AS settings
         FROM pvm_bingo.bingos b JOIN pvm_bingo.themes t ON t.id = b.theme_id
         WHERE b.id = $1",
    )
    .bind(bingo_id)
    .fetch_optional(pool)
    .await
    .with_context(|| format!("failed to read the theme of bingo {bingo_id}"))
}

/// Sets the theme a bingo uses, or with `None` goes back to the default look.
///
/// # Errors
/// Returns an error if the query fails.
pub async fn set_for_bingo(pool: &PgPool, bingo_id: i64, theme_id: Option<i64>) -> Result<()> {
    sqlx::query("UPDATE pvm_bingo.bingos SET theme_id = $2 WHERE id = $1")
        .bind(bingo_id)
        .bind(theme_id)
        .execute(pool)
        .await
        .with_context(|| format!("failed to set the theme of bingo {bingo_id}"))?;
    Ok(())
}

/// Creates or replaces a server's theme of this name with `settings`, keeping the server within
/// [`SERVER_THEMES`]. A replaced theme keeps its id, so bingos using it pick up the change.
///
/// # Errors
/// Returns an error if a query fails.
pub async fn save(
    pool: &PgPool,
    guild_id: i64,
    name: &str,
    settings: &str,
    created_by: i64,
) -> Result<SaveOutcome> {
    let mut transaction = pool
        .begin()
        .await
        .context("failed to start a transaction")?;
    sqlx::query("SELECT pg_advisory_xact_lock($1)")
        .bind(guild_id)
        .execute(&mut *transaction)
        .await
        .context("failed to lock the server's themes")?;
    let updated = sqlx::query(
        "UPDATE pvm_bingo.themes SET name = $2, settings = $3::JSONB, updated_at = now()
         WHERE guild_id = $1 AND LOWER(name) = LOWER($2)",
    )
    .bind(guild_id)
    .bind(name)
    .bind(settings)
    .execute(&mut *transaction)
    .await
    .context("failed to update the theme")?;
    let outcome = if updated.rows_affected() > 0 {
        SaveOutcome::Replaced
    } else {
        let count: i64 =
            sqlx::query_scalar("SELECT COUNT(*) FROM pvm_bingo.themes WHERE guild_id = $1")
                .bind(guild_id)
                .fetch_one(&mut *transaction)
                .await
                .context("failed to count the server's themes")?;
        if count >= SERVER_THEMES {
            return Ok(SaveOutcome::TooMany);
        }
        sqlx::query(
            "INSERT INTO pvm_bingo.themes (guild_id, name, settings, created_by)
             VALUES ($1, $2, $3::JSONB, $4)",
        )
        .bind(guild_id)
        .bind(name)
        .bind(settings)
        .bind(created_by)
        .execute(&mut *transaction)
        .await
        .context("failed to create the theme")?;
        SaveOutcome::Created
    };
    transaction
        .commit()
        .await
        .context("failed to save the theme")?;
    Ok(outcome)
}

/// Deletes a server's own theme by name. Bingos using it go back to the default look. Returns the
/// stored name, or `None` if the server has no such theme.
///
/// # Errors
/// Returns an error if the query fails.
pub async fn delete(pool: &PgPool, guild_id: i64, name: &str) -> Result<Option<String>> {
    sqlx::query_scalar(
        "DELETE FROM pvm_bingo.themes WHERE guild_id = $1 AND LOWER(name) = LOWER($2)
         RETURNING name",
    )
    .bind(guild_id)
    .bind(name.trim())
    .fetch_optional(pool)
    .await
    .with_context(|| format!("failed to delete theme {name:?} of guild {guild_id}"))
}
