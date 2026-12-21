use chrono::{DateTime, Utc};

use crate::commands::common::{
    autocomplete_bingo_name, find_bingo_or_reply, plural, reply_private,
};
use crate::commands::tile::messages::cell_label;
use crate::db::bingos::{self, Bingo};
use crate::db::participants;
use crate::db::tiles::{self, Tile};
use crate::state::{Context, Error};

/// Why a board's contents can no longer change, or `None` while they can.
///
/// The contents are the board size and each tile's cell, drop, count and counting mode. They lock
/// once the bingo starts or anyone has signed up, so nobody joins one board and plays another.
/// Players an admin removed do not count as signed up. Labels, details, tile art and the theme
/// only change how the board looks, so they stay editable.
pub fn content_lock(bingo: &Bingo, now: DateTime<Utc>, signed_up: i64) -> Option<String> {
    let reason = if now >= bingo.starts_at {
        "has started".to_string()
    } else if signed_up > 0 {
        format!("has {} signed up", plural(signed_up, "player"))
    } else {
        return None;
    };
    Some(format!(
        "**{}** {reason}, so its board size and tile contents (cells, drops, counts and modes) are locked. Labels and details can still change with `/tile edit`, pictures with `/tile art`, and the look with `/theme use`.",
        bingo.name
    ))
}

/// Refuses privately when the board's contents are locked, and returns whether they were.
pub async fn refuse_if_locked(ctx: Context<'_>, bingo: &Bingo) -> Result<bool, Error> {
    let signed_up = participants::count_active(&ctx.data().db, bingo.id).await?;
    match content_lock(bingo, Utc::now(), signed_up) {
        Some(refusal) => {
            reply_private(ctx, refusal).await?;
            Ok(true)
        }
        None => Ok(false),
    }
}

/// The cells of the tiles that would fall outside a board of the new size, in board order.
pub fn cells_outside(placed: &[Tile], rows: i32, columns: i32) -> Vec<String> {
    placed
        .iter()
        .filter(|tile| tile.row >= rows || tile.column >= columns)
        .map(|tile| cell_label(tile.row, tile.column))
        .collect()
}

/// Changes the number of rows and columns of a bingo's board.
///
/// Only allowed before the bingo starts and while nobody has signed up, like every change to the
/// board's contents. A smaller board is refused while tiles sit in the rows or columns it would
/// lose: move or clear them first. Growing a board adds empty cells. The reply is private.
#[poise::command(
    slash_command,
    guild_only,
    check = "crate::commands::access::bingo_admin"
)]
pub async fn resize(
    ctx: Context<'_>,
    #[description = "The bingo"]
    #[autocomplete = "autocomplete_bingo_name"]
    bingo: String,
    #[description = "Number of board rows"]
    #[min = 1]
    #[max = 100]
    rows: i32,
    #[description = "Number of board columns"]
    #[min = 1]
    #[max = 100]
    columns: i32,
) -> Result<(), Error> {
    let Some(bingo) = find_bingo_or_reply(ctx, &bingo).await? else {
        return Ok(());
    };
    if refuse_if_locked(ctx, &bingo).await? {
        return Ok(());
    }
    if (rows, columns) == (bingo.board_rows, bingo.board_columns) {
        return reply_private(
            ctx,
            format!("**{}** is already {rows}x{columns}.", bingo.name),
        )
        .await;
    }
    let pool = &ctx.data().db;
    let outside = cells_outside(&tiles::all(pool, bingo.id).await?, rows, columns);
    if !outside.is_empty() {
        return reply_private(
            ctx,
            format!(
                "A {rows}x{columns} board would lose the tiles in {}. Move or replace them first.",
                outside.join(", ")
            ),
        )
        .await;
    }
    bingos::resize(pool, bingo.id, rows, columns).await?;
    reply_private(
        ctx,
        format!(
            "**{}** now has a {rows}x{columns} board, instead of {}x{}.",
            bingo.name, bingo.board_rows, bingo.board_columns
        ),
    )
    .await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::count_mode::CountMode;
    use crate::db::tiles::Target;
    use crate::test_support::bingo;

    fn tile(row: i32, column: i32) -> Tile {
        Tile {
            id: 1,
            row,
            column,
            target: Target::Item {
                id: 1,
                name: "x".to_string(),
            },
            count_mode: CountMode::Total,
            required_count: 1,
            label: None,
            detail: None,
            art: None,
        }
    }

    #[test]
    fn the_contents_lock_at_the_start_or_the_first_sign_up() {
        let winter = bingo();
        let before = winter.starts_at - chrono::Duration::seconds(1);

        assert!(content_lock(&winter, before, 0).is_none());
        assert!(
            content_lock(&winter, before, 2)
                .unwrap()
                .contains("has 2 players signed up")
        );
        assert!(
            content_lock(&winter, winter.starts_at, 0)
                .unwrap()
                .contains("has started")
        );
    }

    #[test]
    fn the_refusal_says_what_can_still_change() {
        let text = content_lock(&bingo(), bingo().starts_at, 0).unwrap();

        assert!(text.contains("`/tile edit`"));
        assert!(text.contains("`/tile art`"));
        assert!(text.contains("`/theme use`"));
    }

    #[test]
    fn only_tiles_beyond_the_new_size_are_in_the_way() {
        let placed = [tile(0, 0), tile(2, 1), tile(1, 3)];

        assert_eq!(cells_outside(&placed, 3, 4), Vec::<String>::new());
        assert_eq!(cells_outside(&placed, 2, 4), ["R3 C2"]);
        assert_eq!(cells_outside(&placed, 2, 3), ["R3 C2", "R2 C4"]);
    }
}
