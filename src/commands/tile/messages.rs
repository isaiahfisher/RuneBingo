use crate::commands::common::plural;
use crate::db::count_mode::CountMode;
use crate::db::tiles::{PlaceOutcome, Placement, Target, Tile};

/// A cell as players read it: row and column, one-based, for example `R2 C3`.
pub fn cell_label(row: i32, column: i32) -> String {
    format!("R{} C{}", row + 1, column + 1)
}

/// What a tile asks for, in words.
///
/// A single item reads "2× Bandos hilt". A set counted in total reads "3 drops from Hilts", and a
/// distinct count reads "2 different from Hilts (of 4)".
pub fn requirement(tile: &Tile) -> String {
    let name = tile.target.name();
    match (&tile.target, tile.count_mode) {
        (Target::Item { .. }, _) => format!("{}× {name}", tile.required_count),
        (Target::Set { .. }, CountMode::Total) => format!(
            "{} from **{name}**",
            plural(i64::from(tile.required_count), "drop")
        ),
        (Target::Set { size, .. }, CountMode::Distinct) => format!(
            "{} different from **{name}** (of {size})",
            tile.required_count
        ),
    }
}

/// One line of a tile listing: the cell, the label if any, the requirement and the points.
pub fn tile_line(tile: &Tile) -> String {
    let mut line = format!("`{}`", cell_label(tile.row, tile.column));
    if let Some(label) = &tile.label {
        line.push_str(&format!(" **{label}**"));
    }
    line.push_str(&format!(
        " · {} · {}",
        requirement(tile),
        plural(i64::from(tile.points), "point")
    ));
    line
}

/// The reply to `/tile edit` after the tile was stored, saying whether the cell was empty.
pub fn placed_message(bingo_name: &str, placement: &Placement) -> String {
    let tile = &placement.tile;
    let cell = cell_label(tile.row, tile.column);
    let line = tile_line(tile);
    match placement.outcome {
        PlaceOutcome::Placed => format!("Placed a tile at {cell} in **{bingo_name}**:\n{line}"),
        PlaceOutcome::Replaced => {
            format!("Updated the tile at {cell} in **{bingo_name}**:\n{line}")
        }
    }
}

/// The reply to `/tile edit` when the options match what the tile already has.
pub fn unchanged_message(bingo_name: &str, tile: &Tile) -> String {
    format!(
        "The tile at {} in **{bingo_name}** already has those values. Nothing was changed.",
        cell_label(tile.row, tile.column)
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tile(target: Target, count_mode: CountMode, required_count: i32) -> Tile {
        Tile {
            id: 1,
            row: 1,
            column: 2,
            target,
            count_mode,
            required_count,
            points: 3,
            label: None,
        }
    }

    fn item(name: &str) -> Target {
        Target::Item {
            id: 1,
            name: name.to_string(),
        }
    }

    fn set(name: &str, size: i64) -> Target {
        Target::Set {
            id: 1,
            name: name.to_string(),
            size,
        }
    }

    #[test]
    fn cells_are_shown_one_based() {
        assert_eq!(cell_label(0, 0), "R1 C1");
        assert_eq!(cell_label(1, 2), "R2 C3");
    }

    #[test]
    fn a_single_item_requirement_shows_the_count_and_name() {
        let t = tile(item("Bandos hilt"), CountMode::Total, 2);

        assert_eq!(requirement(&t), "2× Bandos hilt");
    }

    #[test]
    fn a_set_total_requirement_counts_drops() {
        let t = tile(set("Hilts", 4), CountMode::Total, 3);

        assert_eq!(requirement(&t), "3 drops from **Hilts**");
        assert_eq!(
            requirement(&tile(set("Hilts", 4), CountMode::Total, 1)),
            "1 drop from **Hilts**"
        );
    }

    #[test]
    fn a_distinct_requirement_shows_the_set_size() {
        let t = tile(set("Hilts", 4), CountMode::Distinct, 2);

        assert_eq!(requirement(&t), "2 different from **Hilts** (of 4)");
    }

    #[test]
    fn a_line_shows_cell_label_requirement_and_points() {
        let mut t = tile(item("Bandos hilt"), CountMode::Total, 1);
        t.label = Some("Hilt hunt".to_string());

        assert_eq!(
            tile_line(&t),
            "`R2 C3` **Hilt hunt** · 1× Bandos hilt · 3 points"
        );
    }

    #[test]
    fn a_line_without_a_label_skips_it() {
        let mut t = tile(item("Bandos hilt"), CountMode::Total, 1);
        t.points = 1;

        assert_eq!(tile_line(&t), "`R2 C3` · 1× Bandos hilt · 1 point");
    }

    #[test]
    fn placing_and_replacing_read_differently() {
        let t = tile(item("Bandos hilt"), CountMode::Total, 1);

        let placed = placed_message(
            "Winter",
            &Placement {
                outcome: PlaceOutcome::Placed,
                tile: t.clone(),
            },
        );
        let replaced = placed_message(
            "Winter",
            &Placement {
                outcome: PlaceOutcome::Replaced,
                tile: t,
            },
        );

        assert!(placed.starts_with("Placed a tile at R2 C3 in **Winter**"));
        assert!(replaced.starts_with("Updated the tile at R2 C3 in **Winter**"));
    }

    #[test]
    fn an_unchanged_edit_says_nothing_was_changed() {
        let t = tile(item("Bandos hilt"), CountMode::Total, 1);

        let text = unchanged_message("Winter", &t);

        assert!(text.contains("R2 C3"));
        assert!(text.contains("Nothing was changed"));
    }
}
