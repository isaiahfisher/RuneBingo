use std::collections::HashMap;

use crate::db::bingos::Bingo;
use crate::db::catalog::Catalog;
use crate::db::count_mode::CountMode;
use crate::db::tile_art::{ArtPiece, MAX_ART};
use crate::db::tiles::{Target, Tile};
use crate::render::dates::date_range;

/// The largest count of a single item that is shown by repeating its icon.
const MAX_REPEATED: i32 = 4;

/// The most members of an item set a tile shows by default.
const SET_ART: usize = 4;

/// What a board picture shows, before any layout: the poster's title, the lines under it, and
/// each filled cell.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BoardView {
    pub title: String,
    pub subtitles: Vec<String>,
    pub rows: usize,
    pub columns: usize,
    pub cells: Vec<CellView>,
}

/// One filled cell: its zero-based position, its title and optional detail line, an optional
/// badge, the pictures to show (repeated where one appears more than once), and a team's progress.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CellView {
    pub row: usize,
    pub column: usize,
    pub title: String,
    pub detail: Option<String>,
    pub badge: Option<String>,
    pub art: Vec<ArtPiece>,
    pub state: CellState,
}

/// How far a team has got on a cell. A plain board, with no team, uses `Plain`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CellState {
    Plain,
    Open { have: i32, required: i32 },
    Done,
}

/// A team's progress on the tile at a zero-based position.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CellStatus {
    pub row: usize,
    pub column: usize,
    pub state: CellState,
}

/// Builds the picture of a bingo's board from its tiles. `catalog` gives the members of item sets.
///
/// A tile's chosen art is used when it has some, at most [`MAX_ART`] pieces; otherwise its
/// default icons.
pub fn board_view(bingo: &Bingo, tiles: &[Tile], catalog: &Catalog) -> BoardView {
    let item_names: HashMap<i64, &str> = catalog
        .items
        .iter()
        .map(|item| (item.id, item.name.as_str()))
        .collect();
    let rows = bingo.board_rows.max(0) as usize;
    let columns = bingo.board_columns.max(0) as usize;
    BoardView {
        title: bingo.name.clone(),
        subtitles: vec![date_range(bingo.starts_at, bingo.ends_at)],
        rows,
        columns,
        cells: tiles
            .iter()
            .filter(|tile| (tile.row as usize) < rows && (tile.column as usize) < columns)
            .map(|tile| CellView {
                row: tile.row as usize,
                column: tile.column as usize,
                title: cell_title(tile),
                detail: tile.detail.clone(),
                badge: badge(tile),
                art: match &tile.art {
                    Some(art) if !art.is_empty() => art.iter().take(MAX_ART).cloned().collect(),
                    _ => default_art(tile, catalog, &item_names),
                },
                state: CellState::Plain,
            })
            .collect(),
    }
}

/// Turns a board view into a team's progress view: `summary` becomes the first line under the
/// title, and each cell in `statuses` takes its state. A done cell's badge reads `Done`; an open
/// cell's badge gives its progress, such as `37/100`, in place of the count it asks for.
pub fn with_status(mut view: BoardView, summary: String, statuses: &[CellStatus]) -> BoardView {
    view.subtitles.insert(0, summary);
    for status in statuses {
        let Some(cell) = view
            .cells
            .iter_mut()
            .find(|cell| cell.row == status.row && cell.column == status.column)
        else {
            continue;
        };
        cell.state = status.state;
        cell.badge = match status.state {
            CellState::Plain => cell.badge.take(),
            CellState::Open { have, required } => Some(format!("{have}/{required}")),
            CellState::Done => Some("Done".to_string()),
        };
    }
    view
}

/// Takes the bingo's dates out from under the title, for themes that hide them.
pub fn hide_dates(mut view: BoardView, bingo: &Bingo) -> BoardView {
    let dates = date_range(bingo.starts_at, bingo.ends_at);
    view.subtitles.retain(|subtitle| *subtitle != dates);
    view
}

/// The cell's title: its label, or else the name of its item or set.
pub fn cell_title(tile: &Tile) -> String {
    tile.label
        .clone()
        .unwrap_or_else(|| tile.target.name().to_string())
}

/// The count a cell asks for, shown as a badge, or `None` for a single drop of one item.
///
/// A distinct count that asks for every item of its set reads `Full set`.
pub fn badge(tile: &Tile) -> Option<String> {
    let count = tile.required_count;
    match (&tile.target, tile.count_mode) {
        (Target::Item { .. }, _) if count <= 1 => None,
        (Target::Item { .. }, _) => Some(format!("×{count}")),
        (Target::Set { size, .. }, CountMode::Distinct) if i64::from(count) >= *size => {
            Some("Full set".to_string())
        }
        (Target::Set { .. }, CountMode::Distinct) => Some(format!("{count} different")),
        (Target::Set { .. }, CountMode::Total) if count <= 1 => Some("Any drop".to_string()),
        (Target::Set { .. }, CountMode::Total) => Some(format!("Any {count}")),
    }
}

/// The icons a cell shows when nothing else is chosen.
///
/// A single item asked for up to four times shows its icon that many times, and otherwise once.
/// An item set shows its first few members by name.
pub fn default_art(
    tile: &Tile,
    catalog: &Catalog,
    item_names: &HashMap<i64, &str>,
) -> Vec<ArtPiece> {
    match &tile.target {
        Target::Item { name, .. } => {
            let copies = if tile.required_count <= MAX_REPEATED {
                tile.required_count.max(1) as usize
            } else {
                1
            };
            vec![ArtPiece::Icon(name.clone()); copies]
        }
        Target::Set { id, .. } => catalog
            .sets
            .iter()
            .find(|set| set.id == *id)
            .map(|set| {
                set.item_ids
                    .iter()
                    .filter_map(|item_id| item_names.get(item_id))
                    .take(SET_ART)
                    .map(|name| ArtPiece::Icon(name.to_string()))
                    .collect()
            })
            .unwrap_or_default(),
    }
}

/// Every different picture a view uses, in the order first seen.
pub fn art_pieces(view: &BoardView) -> Vec<ArtPiece> {
    let mut pieces: Vec<ArtPiece> = Vec::new();
    for piece in view.cells.iter().flat_map(|cell| cell.art.iter()) {
        if !pieces.contains(piece) {
            pieces.push(piece.clone());
        }
    }
    pieces
}

/// The names of every different wiki icon a view uses, in the order first seen.
pub fn icon_names(view: &BoardView) -> Vec<String> {
    art_pieces(view)
        .into_iter()
        .filter_map(|piece| match piece {
            ArtPiece::Icon(name) => Some(name),
            ArtPiece::Image(_) => None,
        })
        .collect()
}

/// The names of every different uploaded image a view uses, in the order first seen.
pub fn image_names(view: &BoardView) -> Vec<String> {
    art_pieces(view)
        .into_iter()
        .filter_map(|piece| match piece {
            ArtPiece::Image(name) => Some(name),
            ArtPiece::Icon(_) => None,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::catalog::{CatalogItem, CatalogSet};

    fn item_tile(name: &str, count: i32) -> Tile {
        Tile {
            id: 1,
            row: 0,
            column: 0,
            target: Target::Item {
                id: 1,
                name: name.to_string(),
            },
            count_mode: CountMode::Total,
            required_count: count,
            label: None,
            detail: None,
            art: None,
        }
    }

    fn set_tile(mode: CountMode, count: i32) -> Tile {
        Tile {
            target: Target::Set {
                id: 10,
                name: "GWD1 Hilts".to_string(),
                size: 4,
            },
            count_mode: mode,
            ..item_tile("unused", count)
        }
    }

    fn catalog() -> Catalog {
        let item = |id: i64, name: &str| CatalogItem {
            id,
            name: name.to_string(),
            api_name: None,
        };
        Catalog {
            items: vec![
                item(1, "Armadyl hilt"),
                item(2, "Bandos hilt"),
                item(3, "Saradomin hilt"),
                item(4, "Zamorak hilt"),
                item(5, "Zaros hilt"),
            ],
            sets: vec![CatalogSet {
                id: 10,
                name: "GWD1 Hilts".to_string(),
                item_ids: vec![1, 2, 3, 4, 5],
            }],
        }
    }

    fn names(catalog: &Catalog) -> HashMap<i64, &str> {
        catalog
            .items
            .iter()
            .map(|item| (item.id, item.name.as_str()))
            .collect()
    }

    #[test]
    fn badges_state_the_count_in_words_that_fit_a_cell() {
        assert_eq!(badge(&item_tile("Glacor core", 1)), None);
        assert_eq!(
            badge(&item_tile("Ancient scale", 100)).as_deref(),
            Some("×100")
        );
        assert_eq!(
            badge(&set_tile(CountMode::Total, 1)).as_deref(),
            Some("Any drop")
        );
        assert_eq!(
            badge(&set_tile(CountMode::Total, 3)).as_deref(),
            Some("Any 3")
        );
        assert_eq!(
            badge(&set_tile(CountMode::Distinct, 3)).as_deref(),
            Some("3 different")
        );
        assert_eq!(
            badge(&set_tile(CountMode::Distinct, 4)).as_deref(),
            Some("Full set")
        );
    }

    #[test]
    fn a_small_count_of_one_item_repeats_its_icon() {
        let catalog = catalog();
        let names = names(&catalog);

        assert_eq!(
            default_art(&item_tile("Shard", 2), &catalog, &names),
            [
                ArtPiece::Icon("Shard".to_string()),
                ArtPiece::Icon("Shard".to_string())
            ]
        );
        assert_eq!(
            default_art(&item_tile("Shard", 4), &catalog, &names).len(),
            4
        );
        assert_eq!(
            default_art(&item_tile("Scale", 100), &catalog, &names),
            [ArtPiece::Icon("Scale".to_string())]
        );
    }

    #[test]
    fn a_set_shows_its_first_four_members_by_name() {
        let catalog = catalog();

        let art = default_art(&set_tile(CountMode::Total, 1), &catalog, &names(&catalog));

        let names: Vec<&str> = art.iter().map(ArtPiece::name).collect();
        assert_eq!(
            names,
            [
                "Armadyl hilt",
                "Bandos hilt",
                "Saradomin hilt",
                "Zamorak hilt"
            ]
        );
    }

    #[test]
    fn chosen_art_replaces_the_default_and_is_capped() {
        let catalog = catalog();
        let mut tile = item_tile("Glacor core", 1);
        tile.art = Some(
            (0..7)
                .map(|index| ArtPiece::Image(format!("art {index}")))
                .collect(),
        );
        tile.detail = Some("Hard mode".to_string());
        let bingo = crate::db::bingos::Bingo {
            id: 1,
            name: "Winter".to_string(),
            guild_id: 1,
            starts_at: "2027-01-12T00:00:00Z".parse().unwrap(),
            ends_at: "2027-01-26T00:00:00Z".parse().unwrap(),
            board_rows: 1,
            board_columns: 1,
            member_fee: 0,
            guest_fee: 0,
            team_size: None,
        };

        let view = board_view(&bingo, &[tile], &catalog);

        assert_eq!(view.cells[0].art.len(), MAX_ART);
        assert_eq!(view.cells[0].detail.as_deref(), Some("Hard mode"));
        assert_eq!(image_names(&view)[0], "art 0");
    }

    #[test]
    fn the_title_is_the_label_or_the_target_name() {
        let mut tile = item_tile("Glacor core", 1);
        assert_eq!(cell_title(&tile), "Glacor core");

        tile.label = Some("Frozen Core".to_string());
        assert_eq!(cell_title(&tile), "Frozen Core");
    }

    fn plain(row: usize, column: usize, art: &[&str]) -> CellView {
        CellView {
            row,
            column,
            title: String::new(),
            detail: None,
            badge: Some("×100".to_string()),
            art: art
                .iter()
                .map(|name| ArtPiece::Icon(name.to_string()))
                .collect(),
            state: CellState::Plain,
        }
    }

    #[test]
    fn a_status_view_puts_the_summary_first_and_badges_show_progress() {
        let view = BoardView {
            title: "Black Sails".to_string(),
            subtitles: vec!["Jan 12 – 25, 2027".to_string()],
            rows: 1,
            columns: 3,
            cells: vec![plain(0, 0, &[]), plain(0, 1, &[]), plain(0, 2, &[])],
        };
        let status = |column: usize, state: CellState| CellStatus {
            row: 0,
            column,
            state,
        };

        let view = with_status(
            view,
            "Red · 1 point".to_string(),
            &[
                status(0, CellState::Done),
                status(
                    1,
                    CellState::Open {
                        have: 37,
                        required: 100,
                    },
                ),
                status(5, CellState::Done),
            ],
        );

        assert_eq!(view.subtitles, ["Red · 1 point", "Jan 12 – 25, 2027"]);
        let badges: Vec<Option<&str>> = view
            .cells
            .iter()
            .map(|cell| cell.badge.as_deref())
            .collect();
        assert_eq!(badges, [Some("Done"), Some("37/100"), Some("×100")]);
        assert_eq!(view.cells[0].state, CellState::Done);
        assert_eq!(view.cells[2].state, CellState::Plain);
    }

    #[test]
    fn art_names_are_listed_once_each() {
        let view = BoardView {
            title: String::new(),
            subtitles: Vec::new(),
            rows: 1,
            columns: 2,
            cells: vec![plain(0, 0, &["A", "A"]), plain(0, 1, &["B", "A"])],
        };

        assert_eq!(icon_names(&view), ["A", "B"]);
        assert!(image_names(&view).is_empty());
    }
}
