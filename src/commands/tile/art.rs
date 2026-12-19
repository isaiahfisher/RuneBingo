use poise::serenity_prelude as serenity;
use serenity::{Attachment, AutocompleteChoice, CreateAutocompleteResponse};

use crate::assets::{
    MAX_UPLOAD_BYTES, MAX_UPLOAD_SIDE, SERVER_BYTES, SERVER_FILES, check_quota, clean_name,
    name_from_file, prepare_image,
};
use crate::commands::common::{
    author_id, autocomplete_bingo_name, find_bingo_or_reply, guild_id_of, plural, reply_private,
};
use crate::commands::tile::autocomplete_cell;
use crate::commands::tile::input::{cell_of, parse_cell};
use crate::commands::tile::messages::cell_label;
use crate::db::assets::{self, NewImage, SaveOutcome};
use crate::db::tile_art::{ArtPiece, MAX_ART};
use crate::db::tiles;
use crate::state::{Context, Error};

/// The longest wiki file name accepted as an icon.
const MAX_ICON_NAME_CHARS: usize = 100;

/// The most image names suggested at once, Discord's limit.
const SUGGESTION_LIMIT: i64 = 25;

/// What `/tile art` was asked to do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ArtChoice<'a> {
    Upload,
    Uploaded(&'a str),
    Icons(Vec<ArtPiece>),
    Reset,
}

/// Works out what `/tile art` should do from its options: exactly one of a file, an uploaded
/// image, icons or a reset. `name` only goes with a file.
///
/// # Errors
/// Returns a message for the admin when no choice or more than one is given.
pub fn choose_art<'a>(
    file: bool,
    name: Option<&str>,
    image: Option<&'a str>,
    icons: Option<&str>,
    reset: bool,
) -> Result<ArtChoice<'a>, String> {
    let given = [file, image.is_some(), icons.is_some(), reset]
        .iter()
        .filter(|given| **given)
        .count();
    if given != 1 {
        return Err("Give exactly one of `file`, `image`, `icons` or `reset`.".to_string());
    }
    if name.is_some() && !file {
        return Err("`name` names an uploaded `file`, so give it with one.".to_string());
    }
    if file {
        Ok(ArtChoice::Upload)
    } else if let Some(image) = image {
        Ok(ArtChoice::Uploaded(image))
    } else if let Some(icons) = icons {
        parse_icons(icons).map(ArtChoice::Icons)
    } else {
        Ok(ArtChoice::Reset)
    }
}

/// Reads up to [`MAX_ART`] wiki icon names separated by commas, such as
/// `Bandos hilt, Zaros hilt`.
///
/// # Errors
/// Returns a message for the admin when there are none, too many, or one is too long.
pub fn parse_icons(text: &str) -> Result<Vec<ArtPiece>, String> {
    let names: Vec<String> = text
        .split(',')
        .map(|name| name.split_whitespace().collect::<Vec<_>>().join(" "))
        .filter(|name| !name.is_empty())
        .collect();
    if names.is_empty() || names.len() > MAX_ART {
        return Err(format!(
            "Give 1 to {MAX_ART} icon names, separated by commas."
        ));
    }
    if let Some(long) = names
        .iter()
        .find(|name| name.chars().count() > MAX_ICON_NAME_CHARS)
    {
        return Err(format!(
            "`{}…` is longer than a wiki file name can be.",
            long.chars().take(30).collect::<String>()
        ));
    }
    Ok(names.into_iter().map(ArtPiece::Icon).collect())
}

/// Suggests this server's uploaded images whose names contain what has been typed.
pub(crate) async fn autocomplete_image(
    ctx: Context<'_>,
    partial: &str,
) -> CreateAutocompleteResponse {
    let found = async {
        let guild_id = guild_id_of(ctx)?;
        assets::search_image_names(&ctx.data().db, guild_id, partial, SUGGESTION_LIMIT).await
    }
    .await
    .unwrap_or_else(|error| {
        tracing::warn!(%error, "image autocomplete failed");
        Vec::new()
    });
    CreateAutocompleteResponse::new().set_choices(
        found
            .into_iter()
            .map(|name| AutocompleteChoice::new(name.clone(), name))
            .collect(),
    )
}

/// Checks, shrinks and stores an uploaded image under `name` for the command's server.
///
/// The file is written before the database row, and removed again if the row is refused or
/// fails, so the database never points at a missing file. Replacing an image of the same name
/// removes the old file afterwards.
///
/// # Errors
/// Returns `Ok(Err(message))` for the admin when the upload is refused, and `Err` when storing
/// fails.
pub(crate) async fn store_upload(
    ctx: Context<'_>,
    attachment: &Attachment,
    name: &str,
) -> Result<Result<(), String>, Error> {
    if u64::from(attachment.size) > MAX_UPLOAD_BYTES {
        return Ok(Err(format!(
            "The file is larger than {} MB.",
            MAX_UPLOAD_BYTES / (1024 * 1024)
        )));
    }
    if attachment.width.unwrap_or(0) > MAX_UPLOAD_SIDE
        || attachment.height.unwrap_or(0) > MAX_UPLOAD_SIDE
    {
        return Ok(Err(format!(
            "The image is larger than {MAX_UPLOAD_SIDE} pixels on a side."
        )));
    }
    let bytes = attachment.download().await?;
    let prepared = match tokio::task::spawn_blocking(move || prepare_image(&bytes)).await? {
        Ok(prepared) => prepared,
        Err(message) => return Ok(Err(message)),
    };

    let guild_id = guild_id_of(ctx)?;
    let files = &ctx.data().assets;
    let file_name = files.new_file_name(guild_id, prepared.kind.extension());
    files.write(&file_name, &prepared.bytes).await?;
    let image = NewImage {
        guild_id,
        name,
        file_name: &file_name,
        content_type: prepared.kind.content_type(),
        byte_size: prepared.bytes.len() as i64,
        width: prepared.width,
        height: prepared.height,
        uploaded_by: author_id(ctx)?,
    };
    let saved = assets::save_image(&ctx.data().db, &image, |usage, replacing| {
        check_quota(usage, replacing, image.byte_size)
    })
    .await;
    match saved {
        Ok(SaveOutcome::Saved { replaced }) => {
            if let Some(old) = replaced {
                files.delete(&old).await;
            }
            Ok(Ok(()))
        }
        Ok(SaveOutcome::Refused(message)) => {
            files.delete(&file_name).await;
            Ok(Err(message))
        }
        Err(error) => {
            files.delete(&file_name).await;
            Err(error)
        }
    }
}

/// Chooses the pictures one tile shows, in place of the icons of its item or set.
///
/// Give exactly one of: `file`, an image to upload (PNG, JPEG, WebP or GIF, up to 25 MB and 8000
/// pixels a side; larger than 4096 pixels is shrunk), stored on this server under `name` or its
/// file name, and replacing any image of that name on every tile using it; `image`, an image
/// already uploaded here; `icons`, up to five RuneScape Wiki file names separated by commas, such
/// as `Bandos hilt, Zaros hilt`; or `reset` to go back to the default icons. Each server can keep
/// 100 images and 200 MB. The reply is private.
#[poise::command(
    slash_command,
    guild_only,
    check = "crate::commands::access::bingo_admin"
)]
#[allow(clippy::too_many_arguments)]
pub async fn art(
    ctx: Context<'_>,
    #[description = "The bingo"]
    #[autocomplete = "autocomplete_bingo_name"]
    bingo: String,
    #[description = "The cell, such as R2 C3"]
    #[autocomplete = "autocomplete_cell"]
    cell: String,
    #[description = "An image to upload and show (PNG, JPEG, WebP or GIF)"] file: Option<
        Attachment,
    >,
    #[description = "A name for the uploaded image (default its file name)"] name: Option<String>,
    #[description = "An image already uploaded to this server"]
    #[autocomplete = "autocomplete_image"]
    image: Option<String>,
    #[description = "Up to 5 wiki icon names, separated by commas"] icons: Option<String>,
    #[description = "Go back to the default icons"] reset: Option<bool>,
) -> Result<(), Error> {
    let choice = match choose_art(
        file.is_some(),
        name.as_deref(),
        image.as_deref(),
        icons.as_deref(),
        reset == Some(true),
    ) {
        Ok(choice) => choice,
        Err(message) => return reply_private(ctx, message).await,
    };
    let Some(bingo) = find_bingo_or_reply(ctx, &bingo).await? else {
        return Ok(());
    };
    let Some((row, column)) = parse_cell(&cell) else {
        return reply_private(
            ctx,
            format!("**{}** is not a cell. Type it like `R2 C3`.", cell.trim()),
        )
        .await;
    };
    let (row, column) = match cell_of(row, column, bingo.board_rows, bingo.board_columns) {
        Ok(cell) => cell,
        Err(message) => return reply_private(ctx, message).await,
    };
    let pool = &ctx.data().db;
    let label = cell_label(row, column);
    if tiles::find(pool, bingo.id, row, column).await?.is_none() {
        return reply_private(
            ctx,
            format!(
                "{label} of **{}** is empty. Place a tile there first with `/tile set`.",
                bingo.name
            ),
        )
        .await;
    }
    ctx.defer_ephemeral().await?;

    let (art, done) = match choice {
        ArtChoice::Upload => {
            let Some(attachment) = file.as_ref() else {
                return Ok(());
            };
            let chosen = name.unwrap_or_else(|| name_from_file(&attachment.filename));
            let image_name = match clean_name(&chosen) {
                Ok(image_name) => image_name,
                Err(message) => return reply_private(ctx, message).await,
            };
            if let Err(message) = store_upload(ctx, attachment, &image_name).await? {
                return reply_private(ctx, message).await;
            }
            (
                Some(vec![ArtPiece::Image(image_name.clone())]),
                format!("now shows the uploaded image **{image_name}**"),
            )
        }
        ArtChoice::Uploaded(wanted) => {
            let found =
                assets::find_images(pool, bingo.guild_id, &[wanted.trim().to_string()]).await?;
            let Some(asset) = found.into_iter().next() else {
                return reply_private(
                    ctx,
                    format!(
                        "This server has no image named **{}**. Upload one with `file`, or see them all with `/tile images`.",
                        wanted.trim()
                    ),
                )
                .await;
            };
            (
                Some(vec![ArtPiece::Image(asset.name.clone())]),
                format!("now shows the image **{}**", asset.name),
            )
        }
        ArtChoice::Icons(pieces) => {
            let names: Vec<&str> = pieces.iter().map(ArtPiece::name).collect();
            let done = format!(
                "now shows {}. An icon the wiki has no file for is drawn as a placeholder",
                names
                    .iter()
                    .map(|name| format!("`{name}`"))
                    .collect::<Vec<_>>()
                    .join(", ")
            );
            (Some(pieces), done)
        }
        ArtChoice::Reset => (None, "shows its default icons again".to_string()),
    };
    tiles::set_art(pool, bingo.id, row, column, art.as_deref()).await?;
    reply_private(
        ctx,
        format!(
            "{label} of **{}** {done}. See it with `/board show`.",
            bingo.name
        ),
    )
    .await
}

/// Lists the images uploaded to this server for `/tile art`.
///
/// Shows each image's size and how much of the server's allowance (100 images, 200 MB) they use.
/// The reply is private.
#[poise::command(
    slash_command,
    guild_only,
    check = "crate::commands::access::bingo_admin"
)]
pub async fn images(ctx: Context<'_>) -> Result<(), Error> {
    let found = assets::list_images(&ctx.data().db, guild_id_of(ctx)?).await?;
    if found.is_empty() {
        return reply_private(
            ctx,
            "No images are uploaded yet. Upload one for a tile with `/tile art` and `file`.",
        )
        .await;
    }
    let megabytes = |bytes: i64| bytes as f64 / (1024.0 * 1024.0);
    let total: i64 = found.iter().map(|asset| asset.byte_size).sum();
    let mut text = format!(
        "**{}** of {SERVER_FILES}, using {:.1} MB of {} MB:\n",
        plural(found.len() as i64, "image"),
        megabytes(total),
        SERVER_BYTES / (1024 * 1024)
    );
    let mut shown = 0;
    for asset in &found {
        let size = match (asset.width, asset.height) {
            (Some(width), Some(height)) => format!("{width}×{height}, "),
            _ => String::new(),
        };
        let line = format!(
            "\n• **{}** · {size}{:.2} MB",
            asset.name,
            megabytes(asset.byte_size)
        );
        if text.chars().count() + line.chars().count() > 1900 {
            break;
        }
        text.push_str(&line);
        shown += 1;
    }
    if shown < found.len() {
        text.push_str(&format!("\n…and {} more", found.len() - shown));
    }
    reply_private(ctx, text).await
}

/// Deletes an image uploaded to this server, freeing its space.
///
/// Tiles that showed it draw a placeholder until they get other art, or until an image is uploaded
/// again under the same name. The reply is private.
#[poise::command(
    slash_command,
    guild_only,
    check = "crate::commands::access::bingo_admin"
)]
pub async fn delete_image(
    ctx: Context<'_>,
    #[description = "The image to delete"]
    #[autocomplete = "autocomplete_image"]
    name: String,
) -> Result<(), Error> {
    match assets::delete_image(&ctx.data().db, guild_id_of(ctx)?, name.trim()).await? {
        Some((deleted, file_name)) => {
            ctx.data().assets.delete(&file_name).await;
            reply_private(
                ctx,
                format!(
                    "Deleted **{deleted}**. Tiles that showed it now draw a placeholder; give them other art with `/tile art`."
                ),
            )
            .await
        }
        None => {
            reply_private(
                ctx,
                format!("This server has no image named **{}**.", name.trim()),
            )
            .await
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exactly_one_kind_of_art_is_chosen() {
        assert_eq!(
            choose_art(true, Some("x"), None, None, false),
            Ok(ArtChoice::Upload)
        );
        assert_eq!(
            choose_art(false, None, Some("Bleed"), None, false),
            Ok(ArtChoice::Uploaded("Bleed"))
        );
        assert_eq!(
            choose_art(false, None, None, None, true),
            Ok(ArtChoice::Reset)
        );
        assert!(choose_art(false, None, None, None, false).is_err());
        assert!(choose_art(true, None, Some("Bleed"), None, false).is_err());
        assert!(choose_art(false, Some("x"), Some("Bleed"), None, false).is_err());
    }

    #[test]
    fn icons_are_read_from_a_comma_separated_list() {
        assert_eq!(
            parse_icons(" Bandos hilt ,Zaros  hilt,, ").unwrap(),
            [
                ArtPiece::Icon("Bandos hilt".to_string()),
                ArtPiece::Icon("Zaros hilt".to_string())
            ]
        );
        assert!(parse_icons(" , ").is_err());
        assert!(parse_icons("a,b,c,d,e,f").is_err());
        assert!(parse_icons(&"x".repeat(101)).is_err());
    }
}
