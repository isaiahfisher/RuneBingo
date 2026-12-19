use std::collections::HashMap;
use std::sync::Arc;

use poise::serenity_prelude as serenity;
use serenity::CreateAttachment;

use crate::assets::StoredKind;
use crate::commands::common::plural;
use crate::commands::tile::messages::cell_label;
use crate::db::assets;
use crate::db::bingos::Bingo;
use crate::db::catalog::Catalog;
use crate::db::themes;
use crate::db::tile_art::ArtPiece;
use crate::db::tiles::Tile;
use crate::render::images::ArtImage;
use crate::render::theme::{Theme, parse_settings, resolve};
use crate::render::view::{
    BoardView, CellStatus, board_view, hide_dates, image_names, with_status,
};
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
    let header = format!(
        "Bingo board for {}: {} of {} filled.",
        bingo.name,
        plural(tiles.len() as i64, "tile"),
        plural(cells, "cell")
    );
    let lines = tiles.iter().map(|tile| {
        let name = tile.label.as_deref().unwrap_or(tile.target.name());
        format!("R{} C{}: {name}.", tile.row + 1, tile.column + 1)
    });
    capped(header, lines)
}

/// The alt text of a team's progress picture: the summary, then each tile's cell, name and
/// progress, such as `R1 C2: GWD1 Hilts, 1 of 4.`. `tiles` and `progress` line up.
pub fn status_alt_text(
    bingo: &Bingo,
    summary: &str,
    tiles: &[Tile],
    progress: &[(i32, i32, bool)],
) -> String {
    let header = format!("Bingo board for {}, {summary}.", bingo.name);
    let lines = tiles
        .iter()
        .zip(progress)
        .map(|(tile, (have, required, done))| {
            let name = tile.label.as_deref().unwrap_or(tile.target.name());
            let state = if *done {
                "done".to_string()
            } else {
                format!("{have} of {required}")
            };
            format!("R{} C{}: {name}, {state}.", tile.row + 1, tile.column + 1)
        });
    capped(header, lines)
}

/// Joins `header` and as many whole `lines` as fit in Discord's alt text limit.
fn capped(header: String, lines: impl Iterator<Item = String>) -> String {
    let mut text = header;
    for line in lines {
        if text.chars().count() + line.chars().count() + 1 > MAX_ALT_TEXT {
            break;
        }
        text.push(' ');
        text.push_str(&line);
    }
    text
}

/// The pictures a board could not show: wiki icons with no file, each with the closest wiki file
/// when a search found one, and uploaded image names this server has no image for.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MissingArt {
    pub icons: Vec<(String, Option<String>)>,
    pub images: Vec<String>,
}

impl MissingArt {
    /// Whether nothing is missing.
    pub fn is_empty(&self) -> bool {
        self.icons.is_empty() && self.images.is_empty()
    }
}

/// A cell with pictures that could not be drawn, and which.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CellMissing {
    pub row: usize,
    pub column: usize,
    pub pieces: Vec<ArtPiece>,
}

/// Which cells of a view use a missing picture, in board order.
pub fn missing_by_cell(view: &BoardView, missing: &MissingArt) -> Vec<CellMissing> {
    let absent = |piece: &ArtPiece| match piece {
        ArtPiece::Icon(name) => missing.icons.iter().any(|(icon, _)| icon == name),
        ArtPiece::Image(name) => missing
            .images
            .iter()
            .any(|image| image.eq_ignore_ascii_case(name)),
    };
    let mut cells: Vec<CellMissing> = view
        .cells
        .iter()
        .filter_map(|cell| {
            let mut pieces: Vec<ArtPiece> = Vec::new();
            for piece in cell.art.iter().filter(|piece| absent(piece)) {
                if !pieces.contains(piece) {
                    pieces.push(piece.clone());
                }
            }
            (!pieces.is_empty()).then_some(CellMissing {
                row: cell.row,
                column: cell.column,
                pieces,
            })
        })
        .collect();
    cells.sort_by_key(|cell| (cell.row, cell.column));
    cells
}

/// The warning shown with a preview for pictures that could not be drawn, one line per cell, cut
/// to `max_lines` lines with a count of the rest.
pub fn missing_warning(cells: &[CellMissing], missing: &MissingArt, max_lines: usize) -> String {
    let lines: Vec<String> = cells
        .iter()
        .map(|cell| {
            let names: Vec<String> = cell
                .pieces
                .iter()
                .map(|piece| match piece {
                    ArtPiece::Icon(name) => {
                        let suggestion = missing
                            .icons
                            .iter()
                            .find(|(icon, _)| icon == name)
                            .and_then(|(_, suggestion)| suggestion.as_deref());
                        match suggestion {
                            Some(suggestion) => {
                                format!("no wiki icon for `{name}` (did you mean `{suggestion}`?)")
                            }
                            None => format!("no wiki icon for `{name}`"),
                        }
                    }
                    ArtPiece::Image(name) => format!("no uploaded image named `{name}`"),
                })
                .collect();
            format!(
                "⚠️ `{}`: {}",
                cell_label(cell.row as i32, cell.column as i32),
                names.join("; ")
            )
        })
        .collect();
    cut_lines(&lines, max_lines)
}

/// The `/tile art` commands to copy that fill in each cell's missing pictures: upload a file, or
/// use the suggested wiki icon when there is one. A missing uploaded image is uploaded under its
/// name, so every tile using it is fixed at once.
pub fn fix_commands(
    bingo_name: &str,
    cells: &[CellMissing],
    missing: &MissingArt,
    max_lines: usize,
) -> String {
    let lines: Vec<String> = cells
        .iter()
        .map(|cell| {
            let base = format!(
                "/tile art bingo:{bingo_name} cell:{}",
                cell_label(cell.row as i32, cell.column as i32)
            );
            let image = cell.pieces.iter().find_map(|piece| match piece {
                ArtPiece::Image(name) => Some(name.as_str()),
                ArtPiece::Icon(_) => None,
            });
            let suggested: Vec<&str> = cell
                .pieces
                .iter()
                .filter_map(|piece| match piece {
                    ArtPiece::Icon(name) => missing
                        .icons
                        .iter()
                        .find(|(icon, _)| icon == name)
                        .and_then(|(_, suggestion)| suggestion.as_deref()),
                    ArtPiece::Image(_) => None,
                })
                .collect();
            match (image, suggested.is_empty()) {
                (Some(name), _) => format!("`{base} file: name:{name}`"),
                (None, false) => {
                    format!("`{base} file:` or `{base} icons:{}`", suggested.join(", "))
                }
                (None, true) => format!("`{base} file:`"),
            }
        })
        .collect();
    cut_lines(&lines, max_lines)
}

/// Joins lines, keeping at most `max_lines` and counting the rest.
fn cut_lines(lines: &[String], max_lines: usize) -> String {
    let mut text = lines
        .iter()
        .take(max_lines)
        .cloned()
        .collect::<Vec<_>>()
        .join("\n");
    if lines.len() > max_lines {
        text.push_str(&format!("\n…and {} more", lines.len() - max_lines));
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
    draw(ctx, bingo, view, alt_text(bingo, tiles)).await.0
}

/// Draws a board picture like [`board_picture`], and also reports the pictures it could not show
/// and the cells using them, so a preview can warn about them.
pub async fn checked_board_picture(
    ctx: Context<'_>,
    bingo: &Bingo,
    tiles: &[Tile],
    catalog: &Catalog,
) -> (Option<CreateAttachment>, MissingArt, Vec<CellMissing>) {
    let view = board_view(bingo, tiles, catalog);
    let (picture, images) = draw(ctx, bingo, view.clone(), alt_text(bingo, tiles)).await;
    let missing = MissingArt {
        icons: ctx.data().renderer.missing_icons(&view).await,
        images,
    };
    let cells = missing_by_cell(&view, &missing);
    (picture, missing, cells)
}

/// Draws a team's progress on a board as an attachment: done tiles marked, the rest with their
/// progress, and `summary` under the title. Returns `None` when it cannot be drawn.
pub async fn status_picture(
    ctx: Context<'_>,
    bingo: &Bingo,
    tiles: &[Tile],
    catalog: &Catalog,
    summary: String,
    statuses: &[CellStatus],
    alt: String,
) -> Option<CreateAttachment> {
    let view = with_status(board_view(bingo, tiles, catalog), summary, statuses);
    draw(ctx, bingo, view, alt).await.0
}

/// Draws a board picture in `theme` instead of the bingo's own, to try a theme before using it.
pub async fn themed_board_picture(
    ctx: Context<'_>,
    bingo: &Bingo,
    tiles: &[Tile],
    catalog: &Catalog,
    theme: Theme,
) -> Option<CreateAttachment> {
    let view = board_view(bingo, tiles, catalog);
    draw_in(ctx, bingo, view, alt_text(bingo, tiles), theme)
        .await
        .0
}

/// The look a bingo's pictures use: its theme, or the classic look when it has none or its
/// theme's settings no longer read (which is logged).
pub async fn bingo_theme(ctx: Context<'_>, bingo: &Bingo) -> Theme {
    let row = match themes::for_bingo(&ctx.data().db, bingo.id).await {
        Ok(row) => row,
        Err(error) => {
            tracing::warn!(%error, bingo = bingo.id, "failed to read a bingo's theme");
            None
        }
    };
    let Some(row) = row else {
        return Theme::classic();
    };
    match parse_settings(&row.settings)
        .map_err(|error| vec![error])
        .and_then(|settings| resolve(&settings))
    {
        Ok(theme) => theme,
        Err(problems) => {
            tracing::warn!(theme = row.id, ?problems, "a stored theme no longer reads");
            Theme::classic()
        }
    }
}

/// The uploaded image names a theme draws, its background and logo.
pub fn theme_images(theme: &Theme) -> Vec<String> {
    theme
        .background_image
        .iter()
        .chain(theme.logo.iter().map(|(name, _)| name))
        .cloned()
        .collect()
}

/// Reads uploaded images by name from the bingo's server. Returns them keyed by the names as
/// given, and the names with no image. A file that cannot be read is logged and counts as
/// missing.
async fn load_uploads(
    ctx: Context<'_>,
    bingo: &Bingo,
    names: Vec<String>,
) -> (HashMap<ArtPiece, ArtImage>, Vec<String>) {
    if names.is_empty() {
        return (HashMap::new(), Vec::new());
    }
    let found = match assets::find_images(&ctx.data().db, bingo.guild_id, &names).await {
        Ok(found) => found,
        Err(error) => {
            tracing::warn!(%error, bingo = bingo.id, "failed to look up uploaded images");
            Vec::new()
        }
    };
    let mut images = HashMap::new();
    let mut missing = Vec::new();
    for name in names {
        let Some(asset) = found
            .iter()
            .find(|asset| asset.name.eq_ignore_ascii_case(&name))
        else {
            missing.push(name);
            continue;
        };
        let (Some(width), Some(height)) = (asset.width, asset.height) else {
            missing.push(name);
            continue;
        };
        match ctx.data().assets.read(&asset.file_name).await {
            Ok(bytes) => {
                images.insert(
                    ArtPiece::Image(name),
                    ArtImage {
                        data: Arc::new(bytes),
                        jpeg: StoredKind::from_content_type(&asset.content_type)
                            == Some(StoredKind::Jpeg),
                        width: width.max(1) as u32,
                        height: height.max(1) as u32,
                    },
                );
            }
            Err(error) => {
                tracing::warn!(%error, image = asset.name, "failed to read an uploaded image");
                missing.push(name);
            }
        }
    }
    (images, missing)
}

/// Renders a view as a PNG attachment named after the bingo, in the bingo's theme, with its
/// uploaded images read from disk. Returns the attachment, or `None` after logging a failure,
/// and the tile image names that were missing. A theme's missing background or logo is only left
/// out of the picture.
async fn draw(
    ctx: Context<'_>,
    bingo: &Bingo,
    view: BoardView,
    alt: String,
) -> (Option<CreateAttachment>, Vec<String>) {
    let theme = bingo_theme(ctx, bingo).await;
    draw_in(ctx, bingo, view, alt, theme).await
}

/// Renders a view like [`draw`], in the given theme.
async fn draw_in(
    ctx: Context<'_>,
    bingo: &Bingo,
    view: BoardView,
    alt: String,
    theme: Theme,
) -> (Option<CreateAttachment>, Vec<String>) {
    let view = if theme.show_dates {
        view
    } else {
        hide_dates(view, bingo)
    };
    let tile_images = image_names(&view);
    let mut names = tile_images.clone();
    for name in theme_images(&theme) {
        if !names.iter().any(|known| known.eq_ignore_ascii_case(&name)) {
            names.push(name);
        }
    }
    let (mut uploads, absent) = load_uploads(ctx, bingo, names).await;
    for name in theme_images(&theme) {
        let piece = ArtPiece::Image(name.clone());
        if uploads.contains_key(&piece) {
            continue;
        }
        let found = uploads
            .iter()
            .find(|(known, _)| known.name().eq_ignore_ascii_case(&name))
            .map(|(_, image)| image.clone());
        if let Some(image) = found {
            uploads.insert(piece, image);
        }
    }
    let missing = absent
        .into_iter()
        .filter(|name| tile_images.contains(name))
        .collect();
    let picture = match ctx.data().renderer.render(view, theme, uploads).await {
        Ok(png) => {
            Some(CreateAttachment::bytes(png, file_name(&bingo.name, "png")).description(alt))
        }
        Err(error) => {
            tracing::warn!(%error, bingo = bingo.id, "failed to draw a board picture");
            None
        }
    };
    (picture, missing)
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
            detail: None,
            art: None,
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
    fn status_alt_text_gives_each_tiles_progress() {
        let text = status_alt_text(
            &bingo(),
            "team Red, 1 point",
            &[
                tile(0, 0, "Glacor core", None),
                tile(0, 1, "Ancient scale", None),
            ],
            &[(1, 1, true), (37, 100, false)],
        );

        assert_eq!(
            text,
            "Bingo board for Black Sails, team Red, 1 point. R1 C1: Glacor core, done. R1 C2: Ancient scale, 37 of 100."
        );
    }

    #[test]
    fn alt_text_stays_within_discords_limit() {
        let tiles: Vec<Tile> = (0..25)
            .map(|index| tile(index / 5, index % 5, &"x".repeat(80), None))
            .collect();

        assert!(alt_text(&bingo(), &tiles).chars().count() <= MAX_ALT_TEXT);
    }
    fn view_with(cells: Vec<(usize, usize, Vec<ArtPiece>)>) -> BoardView {
        BoardView {
            title: String::new(),
            subtitles: Vec::new(),
            rows: 3,
            columns: 3,
            cells: cells
                .into_iter()
                .map(|(row, column, art)| crate::render::view::CellView {
                    row,
                    column,
                    title: String::new(),
                    detail: None,
                    badge: None,
                    art,
                    state: crate::render::view::CellState::Plain,
                })
                .collect(),
        }
    }

    fn missing() -> MissingArt {
        MissingArt {
            icons: vec![
                (
                    "Araxyte pet".to_string(),
                    Some("Araxyte pet (gold)".to_string()),
                ),
                ("Mystery".to_string(), None),
            ],
            images: vec!["Frozen".to_string()],
        }
    }

    #[test]
    fn missing_pictures_are_grouped_by_cell_and_turned_into_fix_commands() {
        let icon = |name: &str| ArtPiece::Icon(name.to_string());
        let view = view_with(vec![
            (2, 0, vec![icon("Mystery")]),
            (0, 2, vec![icon("Araxyte pet"), icon("Glacor core")]),
            (1, 1, vec![ArtPiece::Image("frozen".to_string())]),
            (0, 0, vec![icon("Glacor core")]),
        ]);

        let cells = missing_by_cell(&view, &missing());
        let warning = missing_warning(&cells, &missing(), 10);
        let commands = fix_commands("Winter", &cells, &missing(), 10);

        let positions: Vec<(usize, usize)> =
            cells.iter().map(|cell| (cell.row, cell.column)).collect();
        assert_eq!(positions, [(0, 2), (1, 1), (2, 0)]);
        assert_eq!(
            warning,
            "⚠️ `R1 C3`: no wiki icon for `Araxyte pet` (did you mean `Araxyte pet (gold)`?)\n\
             ⚠️ `R2 C2`: no uploaded image named `frozen`\n\
             ⚠️ `R3 C1`: no wiki icon for `Mystery`"
        );
        assert_eq!(
            commands,
            "`/tile art bingo:Winter cell:R1 C3 file:` or `/tile art bingo:Winter cell:R1 C3 icons:Araxyte pet (gold)`\n\
             `/tile art bingo:Winter cell:R2 C2 file: name:frozen`\n\
             `/tile art bingo:Winter cell:R3 C1 file:`"
        );
        assert!(fix_commands("Winter", &cells, &missing(), 1).ends_with("…and 2 more"));
    }
}
