use anyhow::{Context, Result};
use sqlx::PgPool;

use crate::assets::Usage;
use crate::db::contains_pattern;

/// The kind of every asset these queries read and write. Fonts arrive with themes.
const IMAGE: &str = "image";

/// An image uploaded to a server: its name, where it is on disk, and its size.
#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct Asset {
    pub id: i64,
    pub name: String,
    pub file_name: String,
    pub content_type: String,
    pub byte_size: i64,
    pub width: Option<i32>,
    pub height: Option<i32>,
}

/// An image about to be saved under a name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewImage<'a> {
    pub guild_id: i64,
    pub name: &'a str,
    pub file_name: &'a str,
    pub content_type: &'a str,
    pub byte_size: i64,
    pub width: u32,
    pub height: u32,
    pub uploaded_by: i64,
}

/// What saving an image did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SaveOutcome {
    /// Stored. `replaced` is the file of the image it replaced under the same name, now unused.
    Saved { replaced: Option<String> },
    /// Refused by the server's limits, with the message for the admin.
    Refused(String),
}

/// Finds a server's images by name, ignoring case.
///
/// # Errors
/// Returns an error if the query fails.
pub async fn find_images(pool: &PgPool, guild_id: i64, names: &[String]) -> Result<Vec<Asset>> {
    let lowered: Vec<String> = names.iter().map(|name| name.to_lowercase()).collect();
    sqlx::query_as::<_, Asset>(
        "SELECT id, name, file_name, content_type, byte_size, width, height
         FROM pvm_bingo.assets
         WHERE guild_id = $1 AND kind = $2 AND LOWER(name) = ANY($3)",
    )
    .bind(guild_id)
    .bind(IMAGE)
    .bind(&lowered)
    .fetch_all(pool)
    .await
    .with_context(|| format!("failed to look up images of guild {guild_id}"))
}

/// Every image of a server, by name.
///
/// # Errors
/// Returns an error if the query fails.
pub async fn list_images(pool: &PgPool, guild_id: i64) -> Result<Vec<Asset>> {
    sqlx::query_as::<_, Asset>(
        "SELECT id, name, file_name, content_type, byte_size, width, height
         FROM pvm_bingo.assets
         WHERE guild_id = $1 AND kind = $2
         ORDER BY LOWER(name)",
    )
    .bind(guild_id)
    .bind(IMAGE)
    .fetch_all(pool)
    .await
    .with_context(|| format!("failed to list images of guild {guild_id}"))
}

/// The names of a server's images containing `search`, for suggestions.
///
/// # Errors
/// Returns an error if the query fails.
pub async fn search_image_names(
    pool: &PgPool,
    guild_id: i64,
    search: &str,
    limit: i64,
) -> Result<Vec<String>> {
    sqlx::query_scalar(
        "SELECT name FROM pvm_bingo.assets
         WHERE guild_id = $1 AND kind = $2 AND name ILIKE $3
         ORDER BY LOWER(name) LIMIT $4",
    )
    .bind(guild_id)
    .bind(IMAGE)
    .bind(contains_pattern(search))
    .bind(limit)
    .fetch_all(pool)
    .await
    .with_context(|| format!("failed to search images of guild {guild_id}"))
}

/// Saves an image under its name, replacing any image of that name, if `check` allows it.
///
/// The server's uploads are locked while this runs, so two uploads at once cannot both slip past
/// the limits. `check` gets what the server uses now and the size of the image being replaced.
///
/// # Errors
/// Returns an error if a query fails.
pub async fn save_image(
    pool: &PgPool,
    image: &NewImage<'_>,
    check: impl FnOnce(Usage, Option<i64>) -> Result<(), String>,
) -> Result<SaveOutcome> {
    let mut transaction = pool
        .begin()
        .await
        .context("failed to start a transaction")?;
    sqlx::query("SELECT pg_advisory_xact_lock($1)")
        .bind(image.guild_id)
        .execute(&mut *transaction)
        .await
        .context("failed to lock the server's uploads")?;
    let (files, bytes): (i64, i64) = sqlx::query_as(
        "SELECT COUNT(*), COALESCE(SUM(byte_size), 0)::BIGINT
         FROM pvm_bingo.assets WHERE guild_id = $1",
    )
    .bind(image.guild_id)
    .fetch_one(&mut *transaction)
    .await
    .context("failed to read the server's upload usage")?;
    let existing: Option<(i64, i64, String)> = sqlx::query_as(
        "SELECT id, byte_size, file_name FROM pvm_bingo.assets
         WHERE guild_id = $1 AND kind = $2 AND LOWER(name) = LOWER($3)",
    )
    .bind(image.guild_id)
    .bind(IMAGE)
    .bind(image.name)
    .fetch_optional(&mut *transaction)
    .await
    .context("failed to look up the image being replaced")?;

    if let Err(message) = check(Usage { files, bytes }, existing.as_ref().map(|row| row.1)) {
        return Ok(SaveOutcome::Refused(message));
    }

    let width = i32::try_from(image.width).unwrap_or(i32::MAX);
    let height = i32::try_from(image.height).unwrap_or(i32::MAX);
    match &existing {
        Some((id, _, _)) => {
            sqlx::query(
                "UPDATE pvm_bingo.assets
                 SET name = $2, file_name = $3, content_type = $4, byte_size = $5,
                     width = $6, height = $7, uploaded_by = $8, updated_at = now()
                 WHERE id = $1",
            )
            .bind(id)
            .bind(image.name)
            .bind(image.file_name)
            .bind(image.content_type)
            .bind(image.byte_size)
            .bind(width)
            .bind(height)
            .bind(image.uploaded_by)
            .execute(&mut *transaction)
            .await
            .context("failed to replace the image")?;
        }
        None => {
            sqlx::query(
                "INSERT INTO pvm_bingo.assets
                     (guild_id, name, kind, file_name, content_type, byte_size, width, height,
                      uploaded_by)
                 VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9)",
            )
            .bind(image.guild_id)
            .bind(image.name)
            .bind(IMAGE)
            .bind(image.file_name)
            .bind(image.content_type)
            .bind(image.byte_size)
            .bind(width)
            .bind(height)
            .bind(image.uploaded_by)
            .execute(&mut *transaction)
            .await
            .context("failed to save the image")?;
        }
    }
    transaction
        .commit()
        .await
        .context("failed to save the image")?;
    Ok(SaveOutcome::Saved {
        replaced: existing.map(|(_, _, file_name)| file_name),
    })
}

/// Deletes a server's image by name, ignoring case. Returns its stored name and file, or `None`
/// if there was no such image.
///
/// # Errors
/// Returns an error if the query fails.
pub async fn delete_image(
    pool: &PgPool,
    guild_id: i64,
    name: &str,
) -> Result<Option<(String, String)>> {
    sqlx::query_as(
        "DELETE FROM pvm_bingo.assets
         WHERE guild_id = $1 AND kind = $2 AND LOWER(name) = LOWER($3)
         RETURNING name, file_name",
    )
    .bind(guild_id)
    .bind(IMAGE)
    .bind(name)
    .fetch_optional(pool)
    .await
    .with_context(|| format!("failed to delete image {name:?} of guild {guild_id}"))
}
