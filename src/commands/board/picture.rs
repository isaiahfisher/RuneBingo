use poise::serenity_prelude as serenity;
use serenity::CreateAttachment;

use crate::commands::common::plural;
use crate::db::bingos::Bingo;
use crate::db::catalog::Catalog;
use crate::db::tiles::Tile;
use crate::render::view::board_view;
use crate::state::Context;

/// The longest alt text Discord accepts for an attachment.
const MAX_ALT_TEXT: usize = 1024;

/// A file name for a board file: `board-<name>.<extension>`, with the bingo's name in lower case
/// and anything but letters and digits turned into dashes, or `board.<extension>` when nothing is
/// left.
pub fn file_name(bingo_name: &str, extension: &str) -> String {
    let slug: String = bingo_name
        .to_lowercase()
        .chars()
        .map(|character| {
            if character.is_ascii_alphanumeric() {
                character
            } else {
                '-'
            }
        })
        .collect();
    let slug = slug
        .split('-')
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join("-");
    if slug.is_empty() {
        format!("board.{extension}")
    } else {
        format!("board-{slug}.{extension}")
    }
}

/// The alt text of a board picture, read out by screen readers in place of the image: the bingo,
/// how full the board is, and each tile's cell and what it asks for.
pub fn alt_text(bingo: &Bingo, tiles: &[Tile]) -> String {
    let cells = i64::from(bingo.board_rows.max(0)) * i64::from(bingo.board_columns.max(0));
    let mut text = format!(
        "Bingo board for {}: {} of {} filled.",
        bingo.name,
        plural(tiles.len() as i64, "tile"),
        plural(cells, "cell")
    );
    for tile in tiles {
        let name = tile.label.as_deref().unwrap_or(tile.target.name());
        let line = format!(" R{} C{}: {name}.", tile.row + 1, tile.column + 1);
        if text.chars().count() + line.chars().count() > MAX_ALT_TEXT {
            break;
        }
        text.push_str(&line);
    }
    text
}

/// Draws a board picture as an attachment, or returns `None` when it cannot be drawn so the
/// caller can show the board as text instead. Failures are logged.
pub async fn board_picture(
    ctx: Context<'_>,
    bingo: &Bingo,
    tiles: &[Tile],
    catalog: &Catalog,
) -> Option<CreateAttachment> {
    let view = board_view(bingo, tiles, catalog);
    match ctx.data().renderer.render(view).await {
        Ok(png) => Some(
            CreateAttachment::bytes(png, file_name(&bingo.name, "png"))
                .description(alt_text(bingo, tiles)),
        ),
        Err(error) => {
            tracing::warn!(%error, bingo = bingo.id, "failed to draw a board picture");
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::count_mode::CountMode;
    use crate::db::tiles::Target;

    fn bingo() -> Bingo {
        Bingo {
            id: 1,
            name: "Black Sails".to_string(),
            guild_id: 1,
            starts_at: "2027-01-12T00:00:00Z".parse().unwrap(),
            ends_at: "2027-01-26T00:00:00Z".parse().unwrap(),
            board_rows: 5,
            board_columns: 5,
            member_fee: 0,
            guest_fee: 0,
            team_size: None,
        }
    }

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
        }
    }

    #[test]
    fn file_names_keep_only_letters_and_digits() {
        assert_eq!(file_name("Polling test", "json"), "board-polling-test.json");
        assert_eq!(file_name("  Summer '27!! ", "png"), "board-summer-27.png");
        assert_eq!(file_name("!!!", "png"), "board.png");
    }

    #[test]
    fn alt_text_names_the_bingo_and_every_tile() {
        let text = alt_text(
            &bingo(),
            &[
                tile(0, 0, "Glacor core", Some("Frozen Core")),
                tile(4, 4, "Vorkath's spike", None),
            ],
        );

        assert_eq!(
            text,
            "Bingo board for Black Sails: 2 tiles of 25 cells filled. R1 C1: Frozen Core. R5 C5: Vorkath's spike."
        );
    }

    #[test]
    fn alt_text_stays_within_discords_limit() {
        let tiles: Vec<Tile> = (0..25)
            .map(|index| tile(index / 5, index % 5, &"x".repeat(80), None))
            .collect();

        assert!(alt_text(&bingo(), &tiles).chars().count() <= MAX_ALT_TEXT);
    }
}
