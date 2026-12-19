use std::collections::HashMap;

use crate::db::bingos::Bingo;
use crate::db::catalog::Catalog;
use crate::db::count_mode::CountMode;
use crate::db::tiles::{Target, Tile};
use crate::render::dates::date_range;

/// The largest count of a single item that is shown by repeating its icon.
const MAX_REPEATED: i32 = 4;

/// The most members of an item set a tile shows by default.
const SET_ART: usize = 4;

/// What a board picture shows, before any layout: the poster's text and each filled cell.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BoardView {
    pub title: String,
    pub subtitle: Option<String>,
    pub rows: usize,
    pub columns: usize,
    pub cells: Vec<CellView>,
}

/// One filled cell: its zero-based position, its title, an optional badge with the count, and
/// the wiki item names of the icons to show, repeated where an icon appears more than once.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CellView {
    pub row: usize,
    pub column: usize,
    pub title: String,
    pub badge: Option<String>,
    pub art: Vec<String>,
}

/// Builds the picture of a bingo's board from its tiles. `catalog` gives the members of item sets.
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
        subtitle: Some(date_range(bingo.starts_at, bingo.ends_at)),
        rows,
        columns,
        cells: tiles
            .iter()
            .filter(|tile| (tile.row as usize) < rows && (tile.column as usize) < columns)
            .map(|tile| CellView {
                row: tile.row as usize,
                column: tile.column as usize,
                title: cell_title(tile),
                badge: badge(tile),
                art: default_art(tile, catalog, &item_names),
            })
            .collect(),
    }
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
pub fn default_art(tile: &Tile, catalog: &Catalog, item_names: &HashMap<i64, &str>) -> Vec<String> {
    match &tile.target {
        Target::Item { name, .. } => {
            let copies = if tile.required_count <= MAX_REPEATED {
                tile.required_count.max(1) as usize
            } else {
                1
            };
            vec![name.clone(); copies]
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
                    .map(|name| name.to_string())
                    .collect()
            })
            .unwrap_or_default(),
    }
}

/// Every different icon name a view uses, in the order first seen.
pub fn art_names(view: &BoardView) -> Vec<String> {
    let mut names: Vec<String> = Vec::new();
    for name in view.cells.iter().flat_map(|cell| cell.art.iter()) {
        if !names.contains(name) {
            names.push(name.clone());
        }
    }
    names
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
            ["Shard", "Shard"]
        );
        assert_eq!(
            default_art(&item_tile("Shard", 4), &catalog, &names).len(),
            4
        );
        assert_eq!(
            default_art(&item_tile("Scale", 100), &catalog, &names),
            ["Scale"]
        );
    }

    #[test]
    fn a_set_shows_its_first_four_members_by_name() {
        let catalog = catalog();

        let art = default_art(&set_tile(CountMode::Total, 1), &catalog, &names(&catalog));

        assert_eq!(
            art,
            [
                "Armadyl hilt",
                "Bandos hilt",
                "Saradomin hilt",
                "Zamorak hilt"
            ]
        );
    }

    #[test]
    fn the_title_is_the_label_or_the_target_name() {
        let mut tile = item_tile("Glacor core", 1);
        assert_eq!(cell_title(&tile), "Glacor core");

        tile.label = Some("Frozen Core".to_string());
        assert_eq!(cell_title(&tile), "Frozen Core");
    }

    #[test]
    fn art_names_are_listed_once_each() {
        let view = BoardView {
            title: String::new(),
            subtitle: None,
            rows: 1,
            columns: 2,
            cells: vec![
                CellView {
                    row: 0,
                    column: 0,
                    title: String::new(),
                    badge: None,
                    art: vec!["A".to_string(), "A".to_string()],
                },
                CellView {
                    row: 0,
                    column: 1,
                    title: String::new(),
                    badge: None,
                    art: vec!["B".to_string(), "A".to_string()],
                },
            ],
        };

        assert_eq!(art_names(&view), ["A", "B"]);
    }
}
