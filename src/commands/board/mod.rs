mod editor;
mod grid;
mod import;
pub(crate) mod json;
pub(crate) mod lock;
mod picker;
pub(crate) mod picture;
pub(crate) mod status;
mod wizard;

use poise::serenity_prelude as serenity;
use serenity::{Attachment, CreateAttachment, CreateEmbed, CreateEmbedFooter};

use crate::commands::board::editor::Editor;
use crate::commands::board::grid::render_grid;
use crate::commands::board::import::Source;
use crate::commands::board::lock::refuse_if_locked;
use crate::commands::board::picture::{board_picture, file_name};
use crate::commands::board::status::status;
use crate::commands::common::{
    MAX_EMBED_DESCRIPTION, autocomplete_bingo_name, bounded_list, find_bingo_or_reply, plural,
    reply_private,
};
use crate::commands::help::group_help;
use crate::commands::tile::messages::tile_line;
use crate::db::catalog;
use crate::db::tiles::{self, Tile};
use crate::state::{Context, Error};

/// Build, edit, show and export the board of a bingo, and see how a team is doing on it.
///
/// `show`, `status` and `export` are open to everyone. `create`, `edit` and `resize` need Manage
/// Server or a role named `bingo_admin`, each carrying its own check because the group also holds
/// public commands.
#[poise::command(
    slash_command,
    guild_only,
    subcommands(
        "create",
        "edit",
        "crate::commands::board::lock::resize",
        "show",
        "status",
        "export",
        "group_help"
    ),
    subcommand_required
)]
pub async fn board(_ctx: Context<'_>) -> Result<(), Error> {
    Ok(())
}

/// What each cell of the board shows: the tile's label if it has one, else its target's name.
fn cell_texts(rows: usize, columns: usize, tiles: &[Tile]) -> Vec<Option<String>> {
    let mut cells = vec![None; rows * columns];
    for tile in tiles {
        let index = tile.row as usize * columns + tile.column as usize;
        if let Some(cell) = cells.get_mut(index) {
            *cell = Some(tile.name().to_string());
        }
    }
    cells
}

/// The text of the board display: the grid when it fits, then one line per tile.
///
/// The lines are cut off with a count of the ones left out so the text stays under Discord's
/// embed limit.
pub(crate) fn board_text(rows: usize, columns: usize, tiles: &[Tile]) -> String {
    let grid = render_grid(rows, columns, &cell_texts(rows, columns, tiles))
        .map(|grid| format!("{grid}\n"))
        .unwrap_or_default();
    let lines: Vec<String> = tiles.iter().map(tile_line).collect();
    let budget = MAX_EMBED_DESCRIPTION.saturating_sub(grid.chars().count());
    format!("{grid}{}", bounded_list(&lines, budget))
        .trim_end()
        .to_string()
}

/// Builds a bingo's board, in a private editor one cell at a time or all at once from JSON.
///
/// For each cell you pick a boss (or another group) and then its drop, or search by name, set how
/// many are needed and an optional label, then save and move on. Each tile is stored as you save
/// it. Give `json` or `json_file` instead to build the whole board in one go: the bot checks it,
/// shows a preview, and saves it all when you press Save. See `/help topic:Board JSON format`.
/// Use `/board edit` when the board already has tiles, or `/tile set` to fill one cell. Boards
/// can only be built before the bingo starts and while nobody has signed up.
#[poise::command(
    slash_command,
    guild_only,
    check = "crate::commands::access::bingo_admin"
)]
pub async fn create(
    ctx: Context<'_>,
    #[description = "The bingo"]
    #[autocomplete = "autocomplete_bingo_name"]
    bingo: String,
    #[description = "The whole board as JSON, to skip the editor. See /help topic:Board JSON format"]
    json: Option<String>,
    #[description = "The whole board as a .json file, for boards too big to paste into json"]
    json_file: Option<Attachment>,
) -> Result<(), Error> {
    let source = match (&json, &json_file) {
        (Some(_), Some(_)) => {
            return reply_private(ctx, "Give `json` or `json_file`, not both.").await;
        }
        (Some(text), None) => Some(Source::Text(text)),
        (None, Some(file)) => Some(Source::File(file)),
        (None, None) => None,
    };
    let Some(bingo) = find_bingo_or_reply(ctx, &bingo).await? else {
        return Ok(());
    };
    if refuse_if_locked(ctx, &bingo).await? {
        return Ok(());
    }
    let placed = tiles::all(&ctx.data().db, bingo.id).await?;
    if !placed.is_empty() {
        return reply_private(
            ctx,
            format!(
                "**{}** already has {} on its board. Carry on or change it with `/board edit`.",
                bingo.name,
                plural(placed.len() as i64, "tile")
            ),
        )
        .await;
    }
    match source {
        Some(source) => import::run(ctx, bingo, source).await,
        None => wizard::run(ctx, Editor::new(bingo, placed, false)).await,
    }
}

/// Reopens the board editor on a bingo's current board.
///
/// The editor starts on the first empty cell, so a half-built board carries on where it stopped.
/// Use Jump to cell to go to any other cell, or `/tile set` and `/tile edit` to change one cell
/// from a command. Like every change to the board's contents, it is only allowed before the bingo
/// starts and while nobody has signed up.
#[poise::command(
    slash_command,
    guild_only,
    check = "crate::commands::access::bingo_admin"
)]
pub async fn edit(
    ctx: Context<'_>,
    #[description = "The bingo"]
    #[autocomplete = "autocomplete_bingo_name"]
    bingo: String,
) -> Result<(), Error> {
    let Some(bingo) = find_bingo_or_reply(ctx, &bingo).await? else {
        return Ok(());
    };
    if refuse_if_locked(ctx, &bingo).await? {
        return Ok(());
    }
    let placed = tiles::all(&ctx.data().db, bingo.id).await?;
    wizard::run(ctx, Editor::new(bingo, placed, true)).await
}

/// Shows a bingo's board in the channel as a picture.
///
/// Each cell shows the tile's label (or its item or set name), the item icons, and a badge with
/// the count it asks for. Rows and columns are numbered like the cells in `/tile set`, so `R2 C3`
/// is the second row, third column. If the picture cannot be drawn, the board is shown as text.
#[poise::command(slash_command, guild_only)]
pub async fn show(
    ctx: Context<'_>,
    #[description = "The bingo"]
    #[autocomplete = "autocomplete_bingo_name"]
    bingo: String,
) -> Result<(), Error> {
    let Some(bingo) = find_bingo_or_reply(ctx, &bingo).await? else {
        return Ok(());
    };
    let placed = tiles::all(&ctx.data().db, bingo.id).await?;
    if placed.is_empty() {
        return reply_private(
            ctx,
            format!(
                "**{}** has no board yet. An admin can build one with `/board create`.",
                bingo.name
            ),
        )
        .await;
    }

    ctx.defer().await?;
    let catalog = catalog::load(&ctx.data().db).await?;
    if let Some(file) = board_picture(ctx, &bingo, &placed, &catalog).await {
        ctx.send(poise::CreateReply::default().attachment(file))
            .await?;
        return Ok(());
    }

    let rows = bingo.board_rows.max(0) as usize;
    let columns = bingo.board_columns.max(0) as usize;
    let embed = CreateEmbed::new()
        .title(format!("Board: {}", bingo.name))
        .description(board_text(rows, columns, &placed))
        .footer(CreateEmbedFooter::new(format!(
            "{} of {} placed",
            placed.len(),
            plural((rows * columns) as i64, "cell")
        )));
    ctx.send(poise::CreateReply::default().embed(embed)).await?;
    Ok(())
}

/// Sends a bingo's board as a JSON file, in the format `/board create` reads.
///
/// Use it to copy a board to another bingo, or as a template to edit. The reply is private.
#[poise::command(slash_command, guild_only)]
pub async fn export(
    ctx: Context<'_>,
    #[description = "The bingo"]
    #[autocomplete = "autocomplete_bingo_name"]
    bingo: String,
) -> Result<(), Error> {
    let Some(bingo) = find_bingo_or_reply(ctx, &bingo).await? else {
        return Ok(());
    };
    let placed = tiles::all(&ctx.data().db, bingo.id).await?;
    if placed.is_empty() {
        return reply_private(
            ctx,
            format!(
                "**{}** has no board yet, so there is nothing to export.",
                bingo.name
            ),
        )
        .await;
    }
    let file = CreateAttachment::bytes(
        json::export(&placed).into_bytes(),
        file_name(&bingo.name, "json"),
    );
    ctx.send(
        poise::CreateReply::default()
            .content(format!(
                "The board of **{}**, {}. Edit it and pass it to `/board create json_file:` to build the same board in another bingo.",
                bingo.name,
                plural(placed.len() as i64, "tile")
            ))
            .attachment(file)
            .ephemeral(true),
    )
    .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::count_mode::CountMode;
    use crate::db::tiles::Target;

    fn tile(row: i32, column: i32, name: &str, label: Option<&str>) -> Tile {
        Tile {
            id: 1,
            row,
            column,
            target: Target::Item {
                id: 1,
                name: name.to_string(),
            },
            count_mode: CountMode::Total,
            required_count: 1,
            label: label.map(str::to_string),
            detail: None,
            art: None,
        }
    }

    #[test]
    fn cells_show_the_label_or_the_name_and_leave_gaps_empty() {
        let tiles = vec![
            tile(0, 1, "Bandos hilt", None),
            tile(1, 0, "Armadyl hilt", Some("Hunt")),
        ];

        let cells = cell_texts(2, 2, &tiles);

        assert_eq!(
            cells,
            [
                None,
                Some("Bandos hilt".to_string()),
                Some("Hunt".to_string()),
                None
            ]
        );
    }

    #[test]
    fn a_tile_outside_the_board_is_ignored() {
        let cells = cell_texts(1, 1, &[tile(5, 5, "x", None)]);

        assert_eq!(cells, [None]);
    }

    #[test]
    fn the_text_has_the_grid_then_a_line_per_tile() {
        let text = board_text(1, 2, &[tile(0, 0, "Bandos hilt", None)]);

        assert!(text.starts_with("```"));
        assert!(text.contains("`R1 C1` · 1× Bandos hilt"));
    }

    #[test]
    fn a_very_long_tile_list_is_cut_with_a_count() {
        let tiles: Vec<Tile> = (0..200)
            .map(|index| tile(index / 20, index % 20, &"x".repeat(60), None))
            .collect();

        let text = board_text(10, 20, &tiles);

        assert!(text.chars().count() <= MAX_EMBED_DESCRIPTION + 20);
        assert!(text.contains("…and "));
    }
}
