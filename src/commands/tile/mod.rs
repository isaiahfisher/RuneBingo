pub(crate) mod input;
pub(crate) mod messages;

use crate::commands::common::{
    autocomplete_bingo_name, autocomplete_item_name, autocomplete_set_name, find_bingo_or_reply,
    reply_private,
};
use crate::commands::tile::input::{TargetChoice, TargetSource, TileEdit};
use crate::commands::tile::messages::{placed_message, unchanged_message};
use crate::db::count_mode::CountMode;
use crate::db::tiles::{self, Target};
use crate::state::{Context, Error};

/// How a tile counts drops, as offered in `/tile edit`.
#[derive(Debug, Clone, Copy, poise::ChoiceParameter)]
pub enum CountModeChoice {
    #[name = "Total drops"]
    Total,
    #[name = "Different items"]
    Distinct,
}

impl From<CountModeChoice> for CountMode {
    fn from(choice: CountModeChoice) -> Self {
        match choice {
            CountModeChoice::Total => CountMode::Total,
            CountModeChoice::Distinct => CountMode::Distinct,
        }
    }
}

/// Change a single tile on a bingo board.
///
/// Boards are built whole with `/board create` and shown with `/board show`.
#[poise::command(slash_command, guild_only, subcommands("edit"), subcommand_required)]
pub async fn tile(_ctx: Context<'_>) -> Result<(), Error> {
    Ok(())
}

/// Looks up the item or item set the admin named, or tells them privately that it does not exist.
async fn resolve_target(
    ctx: Context<'_>,
    choice: TargetChoice<'_>,
) -> Result<Option<Target>, Error> {
    let pool = &ctx.data().db;
    let (found, noun, name) = match choice {
        TargetChoice::Item(name) => (tiles::find_item_target(pool, name).await?, "item", name),
        TargetChoice::Set(name) => (tiles::find_set_target(pool, name).await?, "item set", name),
    };
    if found.is_none() {
        reply_private(
            ctx,
            format!("There is no {noun} named **{}**.", name.trim()),
        )
        .await?;
    }
    Ok(found)
}

/// Changes one tile of the board, or places a tile in an empty cell.
///
/// Only the options you give change. Everything else stays as it was. In an empty cell, give an
/// `item` or an `item_set`, and the count and points default to 1. Row and column count from 1.
/// Give a blank `label` to remove it. The reply is private.
#[poise::command(
    slash_command,
    guild_only,
    check = "crate::commands::access::bingo_admin"
)]
#[allow(clippy::too_many_arguments)]
pub async fn edit(
    ctx: Context<'_>,
    #[description = "The bingo"]
    #[autocomplete = "autocomplete_bingo_name"]
    bingo: String,
    #[description = "Row, counting from 1"]
    #[min = 1]
    row: i64,
    #[description = "Column, counting from 1"]
    #[min = 1]
    column: i64,
    #[description = "A single item to collect instead"]
    #[autocomplete = "autocomplete_item_name"]
    item: Option<String>,
    #[description = "An item set to collect from instead"]
    #[autocomplete = "autocomplete_set_name"]
    item_set: Option<String>,
    #[description = "How many drops are needed"]
    #[min = 1]
    #[max = 100000]
    required_count: Option<i64>,
    #[description = "How an item set is counted"] mode: Option<CountModeChoice>,
    #[description = "Points the tile is worth"]
    #[min = 0]
    #[max = 100000]
    points: Option<i64>,
    #[description = "A short name shown for the tile. Blank removes it"] label: Option<String>,
) -> Result<(), Error> {
    let Some(bingo) = find_bingo_or_reply(ctx, &bingo).await? else {
        return Ok(());
    };
    let request = TileEdit {
        row,
        column,
        required_count,
        points,
        item: item.as_deref(),
        item_set: item_set.as_deref(),
        mode: mode.map(CountMode::from),
        label: label.as_deref(),
    };
    let draft = match request.check(bingo.board_rows, bingo.board_columns) {
        Ok(draft) => draft,
        Err(message) => return reply_private(ctx, message).await,
    };

    let pool = &ctx.data().db;
    let existing = tiles::find(pool, bingo.id, draft.row, draft.column).await?;
    let target = match draft.target_source(existing.as_ref()) {
        Ok(TargetSource::Keep(target)) => target,
        Ok(TargetSource::LookUp(choice)) => match resolve_target(ctx, choice).await? {
            Some(target) => target,
            None => return Ok(()),
        },
        Err(message) => return reply_private(ctx, message).await,
    };
    let new_tile = match draft.into_new_tile(bingo.id, existing.as_ref(), &target) {
        Ok(tile) => tile,
        Err(message) => return reply_private(ctx, message).await,
    };

    if let Some(current) = existing.as_ref().filter(|tile| new_tile.matches(tile)) {
        return reply_private(ctx, unchanged_message(&bingo.name, current)).await;
    }
    let placement = tiles::place(pool, &new_tile).await?;
    reply_private(ctx, placed_message(&bingo.name, &placement)).await
}
