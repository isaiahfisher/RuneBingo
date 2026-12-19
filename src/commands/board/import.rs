use std::time::Duration;

use poise::serenity_prelude as serenity;
use serenity::{
    Attachment, ButtonStyle, ComponentInteractionCollector, CreateActionRow, CreateButton,
    CreateEmbed, CreateEmbedFooter, CreateInteractionResponse, CreateInteractionResponseMessage,
};

use crate::commands::board::board_text;
use crate::commands::board::json::{self, PlannedTile};
use crate::commands::board::picture::{checked_board_picture, fix_commands, missing_warning};
use crate::commands::common::{plural, reply_private};
use crate::db::bingos::Bingo;
use crate::db::catalog;
use crate::db::tiles::{self, NewTile, PlaceAllOutcome, Tile};
use crate::state::{Context, Error};

/// The largest board file accepted, far more than the biggest board needs.
const MAX_FILE_BYTES: u32 = 64 * 1024;
const SAVE_ID: &str = "board-json-save";
const CANCEL_ID: &str = "board-json-cancel";
const PREVIEW_TIMEOUT: Duration = Duration::from_secs(600);

/// The most cells with missing pictures listed in the preview, keeping it within Discord's limit.
const MAX_WARNING_LINES: usize = 12;

/// The most `/tile art` commands listed after saving, keeping the reply within Discord's limit.
const MAX_FIX_LINES: usize = 8;

/// Where the board JSON came from: pasted into the `json` option, or attached as `json_file`.
pub enum Source<'a> {
    Text(&'a str),
    File(&'a Attachment),
}

/// Why an attached board file was refused before it was read.
fn file_refusal(attachment: &Attachment) -> Option<String> {
    if attachment.size > MAX_FILE_BYTES {
        return Some(format!(
            "`{}` is {} KB. A board file can be at most {} KB.",
            attachment.filename,
            attachment.size.div_ceil(1024),
            MAX_FILE_BYTES / 1024
        ));
    }
    None
}

/// Reads the board JSON from its source, replying with the reason and returning `None` when it
/// cannot be read.
async fn read_source(ctx: Context<'_>, source: Source<'_>) -> Result<Option<String>, Error> {
    let attachment = match source {
        Source::Text(text) => return Ok(Some(text.to_string())),
        Source::File(attachment) => attachment,
    };
    if let Some(refusal) = file_refusal(attachment) {
        reply_private(ctx, refusal).await?;
        return Ok(None);
    }
    let bytes = match attachment.download().await {
        Ok(bytes) => bytes,
        Err(error) => {
            tracing::warn!(%error, file = %attachment.filename, "failed to download a board file");
            reply_private(
                ctx,
                "The file could not be downloaded from Discord. Try again.",
            )
            .await?;
            return Ok(None);
        }
    };
    match String::from_utf8(bytes) {
        Ok(text) => Ok(Some(text)),
        Err(_) => {
            reply_private(
                ctx,
                format!("`{}` is not a text file.", attachment.filename),
            )
            .await?;
            Ok(None)
        }
    }
}

/// The line above the preview picture of a board from JSON.
fn preview_text(bingo: &Bingo, filled: usize) -> String {
    let cells = i64::from(bingo.board_rows.max(0)) * i64::from(bingo.board_columns.max(0));
    format!(
        "Preview of the board for **{}**: {} of {} filled. Nothing is saved until you press **Save**.",
        bingo.name,
        plural(filled as i64, "tile"),
        plural(cells, "cell")
    )
}

/// The preview shown as text when the picture cannot be drawn.
fn preview_embed(bingo: &Bingo, preview: &[Tile]) -> CreateEmbed {
    let rows = bingo.board_rows.max(0) as usize;
    let columns = bingo.board_columns.max(0) as usize;
    CreateEmbed::new()
        .title(format!("Preview: board for {}", bingo.name))
        .description(board_text(rows, columns, preview))
        .footer(CreateEmbedFooter::new(format!(
            "{} of {} filled · nothing is saved until you press Save",
            preview.len(),
            plural((rows * columns) as i64, "cell")
        )))
}

/// Builds a whole board from JSON: checks it, shows a private preview, and saves every tile only
/// when the admin presses Save.
///
/// Any problem in the JSON is listed and nothing is saved. Pictures that cannot be drawn, a wiki
/// icon with no file or an uploaded image that does not exist, are only warnings: the preview names
/// them with a suggested wiki file where one is found, the board can still be saved, and the reply
/// lists the `/tile art` commands that fill them in. Cancelling, or not answering within ten
/// minutes, saves nothing. If tiles were added to the board while the preview was open, nothing is
/// saved either, because a board is never replaced from JSON.
pub async fn run(ctx: Context<'_>, bingo: Bingo, source: Source<'_>) -> Result<(), Error> {
    ctx.defer_ephemeral().await?;
    let Some(text) = read_source(ctx, source).await? else {
        return Ok(());
    };
    let file = match json::parse(&text) {
        Ok(file) => file,
        Err(problem) => {
            return reply_private(ctx, json::problems_text(&[problem])).await;
        }
    };
    let catalog = catalog::load(&ctx.data().db).await?;
    let planned = match json::plan(
        &file,
        bingo.id,
        bingo.board_rows,
        bingo.board_columns,
        &catalog,
    ) {
        Ok(planned) => planned,
        Err(problems) => return reply_private(ctx, json::problems_text(&problems)).await,
    };

    let preview: Vec<Tile> = planned.iter().map(PlannedTile::preview).collect();
    let (picture, missing, missing_cells) =
        checked_board_picture(ctx, &bingo, &preview, &catalog).await;
    let mut content = preview_text(&bingo, preview.len());
    if !missing_cells.is_empty() {
        content.push_str("\n\nSome pictures could not be drawn and show a placeholder. You can still save, then add them with `/tile art`:\n");
        content.push_str(&missing_warning(
            &missing_cells,
            &missing,
            MAX_WARNING_LINES,
        ));
    }
    let buttons = vec![CreateActionRow::Buttons(vec![
        CreateButton::new(SAVE_ID)
            .label("Save")
            .style(ButtonStyle::Success),
        CreateButton::new(CANCEL_ID).label("Cancel"),
    ])];
    let reply = poise::CreateReply::default()
        .components(buttons)
        .ephemeral(true);
    let reply = match picture {
        Some(file) => reply.content(content).attachment(file),
        None => {
            let reply = reply.embed(preview_embed(&bingo, &preview));
            if missing.is_empty() {
                reply
            } else {
                reply.content(content)
            }
        }
    };
    let handle = ctx.send(reply).await?;
    let message_id = handle.message().await?.id;

    let press = ComponentInteractionCollector::new(ctx)
        .message_id(message_id)
        .author_id(ctx.author().id)
        .timeout(PREVIEW_TIMEOUT)
        .await;
    let Some(press) = press else {
        handle.delete(ctx).await?;
        return reply_private(ctx, "Timed out. Nothing was saved.").await;
    };

    let saving = press.data.custom_id == SAVE_ID;
    let text = if saving {
        let new: Vec<NewTile> = planned.into_iter().map(|tile| tile.new).collect();
        match tiles::place_all(&ctx.data().db, bingo.id, &new).await? {
            PlaceAllOutcome::Saved(count) => {
                let mut text = format!(
                    "Saved {} to **{}**. Show it with `/board show`, or change single cells with `/tile set` or `/board edit`.",
                    plural(count as i64, "tile"),
                    bingo.name
                );
                if !missing_cells.is_empty() {
                    text.push_str("\n\nSome tiles are missing a picture. Copy a command to add each one, attaching an image as `file`:\n");
                    text.push_str(&fix_commands(
                        &bingo.name,
                        &missing_cells,
                        &missing,
                        MAX_FIX_LINES,
                    ));
                }
                text
            }
            PlaceAllOutcome::BoardNotEmpty => format!(
                "Tiles were added to **{}** while this preview was open, and a board is never replaced from JSON. Nothing was saved. Use `/board edit` or `/tile set` instead.",
                bingo.name
            ),
        }
    } else {
        "Cancelled. Nothing was saved.".to_string()
    };
    let mut update = CreateInteractionResponseMessage::new()
        .content(text)
        .components(Vec::new());
    if !saving {
        update = update.files(Vec::new()).embeds(Vec::new());
    }
    press
        .create_response(ctx, CreateInteractionResponse::UpdateMessage(update))
        .await?;
    Ok(())
}
