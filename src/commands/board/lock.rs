use chrono::{DateTime, Utc};

use crate::commands::board::picture::board_picture;
use crate::commands::common::{
    autocomplete_bingo_name, capped_list, find_bingo_or_reply, plural, reply_private,
};
use crate::commands::confirm::{Confirmation, confirm_with_picture};
use crate::commands::tile::messages::cell_label;
use crate::db::bingos::{self, Bingo};
use crate::db::catalog;
use crate::db::participants;
use crate::db::tiles::{self, Tile};
use crate::state::{Context, Error};

/// The most tiles the resize prompt lists before only counting the rest.
const MAX_LISTED_TILES: usize = 12;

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

/// Splits a board's tiles into those that fit a board of the new size and those that fall
/// outside it, both in board order.
pub fn split_by_size(placed: Vec<Tile>, rows: i32, columns: i32) -> (Vec<Tile>, Vec<Tile>) {
    placed
        .into_iter()
        .partition(|tile| tile.row < rows && tile.column < columns)
}

/// The question asked before a resize that deletes tiles: the sizes, then each tile that will be
/// deleted by cell and name, cut to [MAX_LISTED_TILES] with a count of the rest.
pub fn resize_prompt(
    bingo: &Bingo,
    rows: i32,
    columns: i32,
    lost: &[Tile],
    pictured: bool,
) -> String {
    let lines: Vec<String> = lost
        .iter()
        .map(|tile| format!("• {}: {}", cell_label(tile.row, tile.column), tile.name()))
        .collect();
    let preview = if pictured {
        "The picture shows the board after the resize."
    } else {
        "The new board could not be drawn, so there is no preview picture."
    };
    format!(
        "Resize **{}** from {}x{} to {rows}x{columns}? {} {} outside the new size and will be deleted, with their labels and pictures:\n{}\n\n{preview}",
        bingo.name,
        bingo.board_rows,
        bingo.board_columns,
        plural(lost.len() as i64, "tile"),
        if lost.len() == 1 { "falls" } else { "fall" },
        capped_list(&lines, MAX_LISTED_TILES),
    )
}

/// Changes the number of rows and columns of a bingo's board.
///
/// Only allowed before the bingo starts and while nobody has signed up, like every change to the
/// board's contents. Growing a board adds empty cells. A smaller board that would lose tiles asks
/// first, listing them beside a picture of the board after the resize; the tiles are deleted only
/// if the admin agrees, the board is still unlocked, and nobody changed it meanwhile. The reply
/// is private.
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
    let (kept, lost) = split_by_size(tiles::all(pool, bingo.id).await?, rows, columns);
    let lost_ids: Vec<i64> = lost.iter().map(|tile| tile.id).collect();
    if !lost.is_empty() {
        ctx.defer_ephemeral().await?;
        let resized = Bingo {
            board_rows: rows,
            board_columns: columns,
            ..bingo.clone()
        };
        let catalog = catalog::load(pool).await?;
        let picture = board_picture(ctx, &resized, &kept, &catalog).await;
        let confirmation = Confirmation {
            prompt: resize_prompt(&bingo, rows, columns, &lost, picture.is_some()),
            confirm_label: "Resize and delete",
            working: "Resizing...",
            unchanged: "The board was not changed.",
        };
        if !confirm_with_picture(ctx, confirmation, picture).await? {
            return Ok(());
        }
        if refuse_if_locked(ctx, &bingo).await? {
            return Ok(());
        }
    }
    if !bingos::resize(pool, bingo.id, rows, columns, &lost_ids).await? {
        return reply_private(
            ctx,
            format!(
                "The board of **{}** changed while you were deciding, so nothing was resized or deleted. Run the command again to see the new preview.",
                bingo.name
            ),
        )
        .await;
    }
    let deleted = if lost.is_empty() {
        String::new()
    } else {
        format!(" {} deleted.", plural(lost.len() as i64, "tile"))
    };
    reply_private(
        ctx,
        format!(
            "**{}** now has a {rows}x{columns} board, instead of {}x{}.{deleted}",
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

    fn cells(tiles: &[Tile]) -> Vec<String> {
        tiles
            .iter()
            .map(|tile| cell_label(tile.row, tile.column))
            .collect()
    }

    #[test]
    fn only_tiles_beyond_the_new_size_are_lost() {
        let placed = vec![tile(0, 0), tile(2, 1), tile(1, 3)];

        let (kept, lost) = split_by_size(placed.clone(), 3, 4);
        assert_eq!(
            (cells(&kept).len(), cells(&lost)),
            (3, Vec::<String>::new())
        );
        let (_, lost) = split_by_size(placed.clone(), 2, 4);
        assert_eq!(cells(&lost), ["R3 C2"]);
        let (kept, lost) = split_by_size(placed, 2, 3);
        assert_eq!(
            (cells(&kept), cells(&lost)),
            (
                vec!["R1 C1".to_string()],
                vec!["R3 C2".to_string(), "R2 C4".to_string()]
            )
        );
    }

    #[test]
    fn the_resize_prompt_lists_each_lost_tile_and_the_preview() {
        let mut labelled = tile(4, 0);
        labelled.label = Some("Barrows Grind".to_string());
        let lost = [labelled, tile(4, 1)];

        let text = resize_prompt(&bingo(), 4, 5, &lost, true);

        assert!(text.starts_with("Resize **"), "{text}");
        assert!(text.contains("to 4x5? 2 tiles fall outside"), "{text}");
        assert!(
            text.contains("• R5 C1: Barrows Grind\n• R5 C2: x"),
            "{text}"
        );
        assert!(text.ends_with("The picture shows the board after the resize."));
        let one = resize_prompt(&bingo(), 4, 5, &lost[..1], false);
        assert!(one.contains("1 tile falls outside"), "{one}");
        assert!(one.ends_with("so there is no preview picture."));
        let many: Vec<Tile> = (0..20).map(|column| tile(9, column)).collect();
        assert!(resize_prompt(&bingo(), 4, 5, &many, true).contains("…and 8 more"));
    }
}
