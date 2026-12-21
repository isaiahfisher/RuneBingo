pub(crate) mod art;
pub(crate) mod input;
pub(crate) mod messages;

use poise::serenity_prelude as serenity;
use serenity::{AutocompleteChoice, CreateAutocompleteResponse, ResolvedValue};

use crate::commands::board::lock::refuse_if_locked;
use crate::commands::common::{
    AUTOCOMPLETE_LIMIT, autocomplete_bingo_name, autocomplete_item_name, autocomplete_set_name,
    find_bingo_or_reply, guild_id_of, reply_private, truncate_label,
};
use crate::commands::help::group_help;
use crate::commands::tile::input::{
    DropName, TargetChoice, TargetSource, TileEdit, board_cell, check_tile_values, clean_detail,
    drop_value, new_tile_for, parse_drop,
};
use crate::commands::tile::messages::{cell_label, placed_message, unchanged_message};
use crate::db::bingos;
use crate::db::count_mode::CountMode;
use crate::db::tiles::{self, NewTile, Target, Tile};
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
/// Boards are built whole with `/board create` and shown with `/board show`. `/tile set` fills a
/// cell in one command, and `/tile edit` changes some values of a cell and keeps the rest.
/// `/tile art` picks the pictures a tile shows, and `/tile images` lists the images uploaded
/// for this server.
#[poise::command(
    slash_command,
    guild_only,
    subcommands(
        "set",
        "edit",
        "crate::commands::tile::art::art",
        "crate::commands::tile::art::images",
        "crate::commands::tile::art::delete_image",
        "group_help"
    ),
    subcommand_required
)]
pub async fn tile(_ctx: Context<'_>) -> Result<(), Error> {
    Ok(())
}

/// The bingo name already typed into the command being autocompleted, if any.
fn typed_bingo_name<'a>(ctx: &'a Context<'_>) -> Option<&'a str> {
    let poise::Context::Application(app) = ctx else {
        return None;
    };
    app.args
        .iter()
        .find(|option| option.name == "bingo")
        .and_then(|option| match &option.value {
            ResolvedValue::String(name) => Some(*name),
            _ => None,
        })
}

/// One suggestion per cell of the board, empty cells first, each in board order.
///
/// A suggestion reads like "R2 C3 · empty" or "R2 C3 · Bandos hilt" and submits "R2 C3". Typed
/// text filters the suggestions ignoring case and spaces, so "r2c" finds every cell of row 2.
fn cell_suggestions(
    rows: i32,
    columns: i32,
    placed: &[Tile],
    typed: &str,
) -> Vec<(String, String)> {
    let squash = |text: &str| {
        text.chars()
            .filter(|character| !character.is_whitespace())
            .collect::<String>()
            .to_lowercase()
    };
    let wanted = squash(typed);
    let mut empty = Vec::new();
    let mut filled = Vec::new();
    for row in 0..rows.max(0) {
        for column in 0..columns.max(0) {
            let cell = cell_label(row, column);
            let tile = placed
                .iter()
                .find(|tile| tile.row == row && tile.column == column);
            let shown = match tile {
                Some(tile) => tile.name().to_string(),
                None => "empty".to_string(),
            };
            let name = truncate_label(&format!("{cell} · {shown}"));
            if !squash(&name).contains(&wanted) {
                continue;
            }
            match tile {
                Some(_) => filled.push((name, cell)),
                None => empty.push((name, cell)),
            }
        }
    }
    empty
        .into_iter()
        .chain(filled)
        .take(AUTOCOMPLETE_LIMIT as usize)
        .collect()
}

/// Suggests the cells of the bingo chosen in the same command, empty cells first.
///
/// Nothing is suggested until a bingo is chosen. A failed lookup is logged and gives no
/// suggestions, so the admin can still type a cell such as `R2 C3`.
pub(crate) async fn autocomplete_cell(
    ctx: Context<'_>,
    partial: &str,
) -> CreateAutocompleteResponse {
    let lookup = async {
        let Some(name) = typed_bingo_name(&ctx) else {
            return Ok(Vec::new());
        };
        let pool = &ctx.data().db;
        let Some(bingo) = bingos::find_by_name(pool, guild_id_of(ctx)?, name).await? else {
            return Ok(Vec::new());
        };
        let placed = tiles::all(pool, bingo.id).await?;
        Ok::<_, Error>(cell_suggestions(
            bingo.board_rows,
            bingo.board_columns,
            &placed,
            partial,
        ))
    };
    let choices = lookup.await.unwrap_or_else(|error| {
        tracing::warn!(%error, "cell autocomplete failed");
        Vec::new()
    });
    CreateAutocompleteResponse::new().set_choices(
        choices
            .into_iter()
            .map(|(name, value)| AutocompleteChoice::new(name, value))
            .collect(),
    )
}

/// How a drop suggestion reads: the item's name, or the set's name with its size.
fn drop_suggestion_name(target: &Target) -> String {
    match target {
        Target::Item { name, .. } => truncate_label(name),
        Target::Set { name, size, .. } => truncate_label(&format!("{name} · item set of {size}")),
    }
}

/// Suggests the items and item sets whose names contain what has been typed.
///
/// A set's suggestion shows its size, so "General Graardor drops · item set of 8" is easy to tell
/// from a single item.
async fn autocomplete_drop(ctx: Context<'_>, partial: &str) -> CreateAutocompleteResponse {
    let found = tiles::search_targets(&ctx.data().db, partial, AUTOCOMPLETE_LIMIT, 0)
        .await
        .unwrap_or_else(|error| {
            tracing::warn!(%error, "drop autocomplete failed");
            Vec::new()
        });
    CreateAutocompleteResponse::new().set_choices(
        found
            .iter()
            .map(|target| AutocompleteChoice::new(drop_suggestion_name(target), drop_value(target)))
            .collect(),
    )
}

/// Finds the drop named in `/tile set`. Typed text that matches no suggestion is tried as an item
/// first, then as an item set.
async fn resolve_drop(pool: &sqlx::PgPool, name: DropName<'_>) -> anyhow::Result<Option<Target>> {
    match name {
        DropName::Item(name) => tiles::find_item_target(pool, name).await,
        DropName::Set(name) => tiles::find_set_target(pool, name).await,
        DropName::Either(name) => match tiles::find_item_target(pool, name).await? {
            Some(target) => Ok(Some(target)),
            None => tiles::find_set_target(pool, name).await,
        },
    }
}

/// Fills one cell of a board in a single command, for admins who know what they want.
///
/// Both `cell` and `drop` suggest as you type: cells show what they hold, empty ones first, and
/// drops search every item and item set. Whatever the cell held before is replaced: options left
/// out take their defaults (1 drop, counting total drops, no label or detail). Art chosen with
/// `/tile art` stays if the cell keeps the same drop. Use `/tile edit` to change some values and
/// keep the rest. Only allowed before the bingo starts and while nobody has signed up. The reply
/// is private.
#[poise::command(
    slash_command,
    guild_only,
    check = "crate::commands::access::bingo_admin"
)]
#[allow(clippy::too_many_arguments)]
pub async fn set(
    ctx: Context<'_>,
    #[description = "The bingo"]
    #[autocomplete = "autocomplete_bingo_name"]
    bingo: String,
    #[description = "The cell, such as R2 C3"]
    #[autocomplete = "autocomplete_cell"]
    cell: String,
    #[description = "The item or item set to collect"]
    #[autocomplete = "autocomplete_drop"]
    drop: String,
    #[description = "How many drops are needed (default 1)"]
    #[min = 1]
    #[max = 100000]
    required_count: Option<i64>,
    #[description = "How an item set is counted (default total drops)"] mode: Option<
        CountModeChoice,
    >,
    #[description = "A short name shown for the tile"] label: Option<String>,
    #[description = "A second line under the name, such as Hard mode only"] detail: Option<String>,
) -> Result<(), Error> {
    let Some(bingo) = find_bingo_or_reply(ctx, &bingo).await? else {
        return Ok(());
    };
    if refuse_if_locked(ctx, &bingo).await? {
        return Ok(());
    }
    let cell = match board_cell(&cell, bingo.board_rows, bingo.board_columns) {
        Ok(cell) => cell,
        Err(message) => return reply_private(ctx, message).await,
    };
    let (required_count, label) = match check_tile_values(required_count, label.as_deref()) {
        Ok(values) => values,
        Err(message) => return reply_private(ctx, message).await,
    };
    let detail = match detail.as_deref().map(clean_detail).transpose() {
        Ok(detail) => detail.flatten(),
        Err(message) => return reply_private(ctx, message).await,
    };

    let pool = &ctx.data().db;
    let Some(target) = resolve_drop(pool, parse_drop(&drop)).await? else {
        return reply_private(
            ctx,
            format!(
                "There is no item or item set named **{}**. Pick one from the suggestions.",
                drop.trim()
            ),
        )
        .await;
    };
    let mode = mode.map(CountMode::from);
    if !target.is_set() && mode == Some(CountMode::Distinct) {
        return reply_private(
            ctx,
            "A tile on a single item can only count the total. Use an item set for a distinct count.",
        )
        .await;
    }
    let new_tile = match new_tile_for(
        bingo.id,
        cell,
        &target,
        mode.unwrap_or(CountMode::Total),
        required_count,
        label,
    ) {
        Ok(tile) => NewTile { detail, ..tile },
        Err(message) => return reply_private(ctx, message).await,
    };

    let existing = tiles::find(pool, bingo.id, cell.0, cell.1).await?;
    if let Some(current) = existing.as_ref().filter(|tile| new_tile.matches(tile)) {
        return reply_private(ctx, unchanged_message(&bingo.name, current)).await;
    }
    let placement = tiles::place(pool, &new_tile).await?;
    reply_private(ctx, placed_message(&bingo.name, &placement)).await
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
/// `item` or an `item_set`, and the count defaults to 1. Row and column count from 1.
/// Give a blank `label` or `detail` to remove it. Once the bingo starts or anyone signs up, only
/// the label and detail can change. The reply is private.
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
    #[description = "A short name shown for the tile. Blank removes it"] label: Option<String>,
    #[description = "A second line under the name. Blank removes it"] detail: Option<String>,
) -> Result<(), Error> {
    let Some(bingo) = find_bingo_or_reply(ctx, &bingo).await? else {
        return Ok(());
    };
    let changes_contents =
        item.is_some() || item_set.is_some() || required_count.is_some() || mode.is_some();
    let request = TileEdit {
        row,
        column,
        required_count,
        item: item.as_deref(),
        item_set: item_set.as_deref(),
        mode: mode.map(CountMode::from),
        label: label.as_deref(),
        detail: detail.as_deref(),
    };
    let draft = match request.check(bingo.board_rows, bingo.board_columns) {
        Ok(draft) => draft,
        Err(message) => return reply_private(ctx, message).await,
    };

    let pool = &ctx.data().db;
    let existing = tiles::find(pool, bingo.id, draft.row, draft.column).await?;
    if (existing.is_none() || changes_contents) && refuse_if_locked(ctx, &bingo).await? {
        return Ok(());
    }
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

#[cfg(test)]
mod tests {
    use super::*;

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
    fn cell_suggestions_list_empty_cells_first_and_show_what_is_placed() {
        let placed = [
            tile(0, 0, "Bandos hilt", None),
            tile(1, 1, "Armadyl hilt", Some("Hunt")),
        ];

        let suggestions = cell_suggestions(2, 2, &placed, "");

        assert_eq!(
            suggestions,
            [
                ("R1 C2 · empty".to_string(), "R1 C2".to_string()),
                ("R2 C1 · empty".to_string(), "R2 C1".to_string()),
                ("R1 C1 · Bandos hilt".to_string(), "R1 C1".to_string()),
                ("R2 C2 · Hunt".to_string(), "R2 C2".to_string()),
            ]
        );
    }

    #[test]
    fn cell_suggestions_filter_ignoring_case_and_spaces_and_stop_at_25() {
        let placed = [tile(0, 0, "Bandos hilt", None)];

        let row_two: Vec<String> = cell_suggestions(3, 3, &placed, "r2c")
            .into_iter()
            .map(|(_, value)| value)
            .collect();
        let by_name = cell_suggestions(3, 3, &placed, "BANDOS");

        assert_eq!(row_two, ["R2 C1", "R2 C2", "R2 C3"]);
        assert_eq!(by_name.len(), 1);
        assert_eq!(cell_suggestions(10, 10, &[], "").len(), 25);
    }

    #[test]
    fn a_set_suggestion_shows_its_size() {
        let set = Target::Set {
            id: 1,
            name: "Hilts".to_string(),
            size: 4,
        };
        let item = Target::Item {
            id: 2,
            name: "Bandos hilt".to_string(),
        };

        assert_eq!(drop_suggestion_name(&set), "Hilts · item set of 4");
        assert_eq!(drop_suggestion_name(&item), "Bandos hilt");
    }
}
