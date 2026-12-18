use crate::commands::tile::input::{cell_of, new_tile_for};
use crate::db::bingos::Bingo;
use crate::db::count_mode::CountMode;
use crate::db::tiles::{NewTile, Target, Tile};

const DEFAULT_COUNT: i32 = 1;
const DEFAULT_POINTS: i32 = 1;

/// Identifies a target in the picker: whether it is an item set, and its id. An item and a set
/// can share an id.
pub type Key = (bool, i64);

/// The values being worked on for the cell under the cursor, not yet stored.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pending {
    pub target: Option<Target>,
    pub mode: CountMode,
    pub required_count: i32,
    pub points: i32,
    pub label: Option<String>,
}

/// Everything the board editor remembers between button presses.
///
/// Tiles are stored the moment they are saved, so the editor only holds the tile being worked on
/// and a copy of the board for the preview. Losing it, for example when the bot restarts, loses
/// nothing but unsaved changes to the current cell.
pub struct Editor {
    pub bingo: Bingo,
    slots: Vec<Option<Tile>>,
    cursor: usize,
    pub pending: Pending,
    carry: (i32, i32),
    pub search: String,
    pub page: i64,
    pub notice: Option<String>,
}

impl Editor {
    /// Opens the editor on a bingo's board.
    ///
    /// With `resume`, the cursor starts on the first empty cell so a half-built board carries on
    /// where it stopped. Otherwise it starts on the first cell. Tiles outside the board, which can
    /// only exist if a board was shrunk, are ignored.
    pub fn new(bingo: Bingo, tiles: Vec<Tile>, resume: bool) -> Self {
        let cells = (bingo.board_rows.max(0) as usize) * (bingo.board_columns.max(0) as usize);
        let columns = bingo.board_columns.max(1) as usize;
        let mut slots: Vec<Option<Tile>> = vec![None; cells];
        for tile in tiles {
            let index = tile.row as usize * columns + tile.column as usize;
            if let Some(slot) = slots.get_mut(index) {
                *slot = Some(tile);
            }
        }
        let cursor = if resume {
            slots.iter().position(Option::is_none).unwrap_or(0)
        } else {
            0
        };
        let mut editor = Self {
            bingo,
            slots,
            cursor,
            pending: blank((DEFAULT_COUNT, DEFAULT_POINTS)),
            carry: (DEFAULT_COUNT, DEFAULT_POINTS),
            search: String::new(),
            page: 0,
            notice: None,
        };
        editor.reset_pending();
        editor
    }

    /// How many cells the board has.
    pub fn cells(&self) -> usize {
        self.slots.len()
    }

    /// How many cells already hold a tile.
    pub fn filled(&self) -> usize {
        self.slots.iter().flatten().count()
    }

    /// The cursor as a one-based position in board order, for example 7 for the seventh cell.
    pub fn position(&self) -> usize {
        self.cursor + 1
    }

    /// The cell under the cursor as zero-based `(row, column)`.
    pub fn cursor_cell(&self) -> (i32, i32) {
        let columns = self.bingo.board_columns.max(1) as usize;
        (
            (self.cursor / columns) as i32,
            (self.cursor % columns) as i32,
        )
    }

    /// The stored tile in the cell under the cursor, if there is one.
    pub fn existing(&self) -> Option<&Tile> {
        self.slots.get(self.cursor).and_then(Option::as_ref)
    }

    /// Whether the cursor is on the last cell.
    pub fn at_last_cell(&self) -> bool {
        self.cursor + 1 >= self.slots.len()
    }

    /// Whether the cursor is on the first cell.
    pub fn at_first_cell(&self) -> bool {
        self.cursor == 0
    }

    /// Whether the values being worked on differ from what is stored for this cell.
    pub fn is_dirty(&self) -> bool {
        match self.existing() {
            None => self.pending.target.is_some(),
            Some(tile) => {
                let stored = Pending {
                    target: Some(tile.target.clone()),
                    mode: tile.count_mode,
                    required_count: tile.required_count,
                    points: tile.points,
                    label: tile.label.clone(),
                };
                self.pending != stored
            }
        }
    }

    /// Moves to the next cell, dropping unsaved changes to this one. Returns whether it moved.
    pub fn next(&mut self) -> bool {
        if self.at_last_cell() {
            return false;
        }
        self.cursor += 1;
        self.reset_pending();
        true
    }

    /// Moves to the previous cell, dropping unsaved changes to this one. Returns whether it moved.
    pub fn previous(&mut self) -> bool {
        if self.at_first_cell() {
            return false;
        }
        self.cursor -= 1;
        self.reset_pending();
        true
    }

    /// Moves to a cell given as the one-based row and column an admin typed.
    ///
    /// # Errors
    /// Returns a message stating the board's size if the cell is not on it.
    pub fn jump(&mut self, row: i64, column: i64) -> Result<(), String> {
        let (row, column) = cell_of(row, column, self.bingo.board_rows, self.bingo.board_columns)?;
        self.cursor = row as usize * self.bingo.board_columns as usize + column as usize;
        self.reset_pending();
        Ok(())
    }

    /// Chooses the drop for this cell. An item is always counted in total.
    pub fn pick(&mut self, target: Target) {
        if !target.is_set() {
            self.pending.mode = CountMode::Total;
        }
        self.pending.target = Some(target);
    }

    /// Flips an item set between counting total drops and counting different items.
    pub fn toggle_mode(&mut self) {
        if self.pending.target.as_ref().is_some_and(Target::is_set) {
            self.pending.mode = match self.pending.mode {
                CountMode::Total => CountMode::Distinct,
                CountMode::Distinct => CountMode::Total,
            };
        }
    }

    /// Sets the amount, points and label typed into the form.
    pub fn apply_form(&mut self, required_count: i32, points: i32, label: Option<String>) {
        self.pending.required_count = required_count;
        self.pending.points = points;
        self.pending.label = label;
    }

    /// Builds the tile to store for the cell under the cursor.
    ///
    /// # Errors
    /// Returns a message if no drop is picked or the count rules are broken.
    pub fn build(&self) -> Result<NewTile, String> {
        let target = self
            .pending
            .target
            .as_ref()
            .ok_or("Pick a drop for this cell first.")?;
        new_tile_for(
            self.bingo.id,
            self.cursor_cell(),
            target,
            self.pending.mode,
            self.pending.required_count,
            self.pending.points,
            self.pending.label.clone(),
        )
    }

    /// Records that the tile under the cursor was stored. Its amount and points become the
    /// starting values for the next empty cell.
    pub fn saved(&mut self, tile: Tile) {
        self.carry = (tile.required_count, tile.points);
        if let Some(slot) = self.slots.get_mut(self.cursor) {
            *slot = Some(tile);
        }
        self.reset_pending();
    }

    /// Records that the tile under the cursor was removed.
    pub fn cleared(&mut self) {
        if let Some(slot) = self.slots.get_mut(self.cursor) {
            *slot = None;
        }
        self.reset_pending();
    }

    /// The text of every cell for the preview, row by row.
    ///
    /// The cell under the cursor shows what is being worked on and is marked with `>`.
    pub fn preview_cells(&self) -> Vec<Option<String>> {
        self.slots
            .iter()
            .enumerate()
            .map(|(index, slot)| {
                if index == self.cursor {
                    let shown = self
                        .pending
                        .target
                        .as_ref()
                        .map(|target| target.name().to_string())
                        .unwrap_or_else(|| "?".to_string());
                    return Some(format!(">{shown}"));
                }
                slot.as_ref().map(|tile| {
                    tile.label
                        .clone()
                        .unwrap_or_else(|| tile.target.name().to_string())
                })
            })
            .collect()
    }

    fn reset_pending(&mut self) {
        self.pending = match self.existing() {
            Some(tile) => Pending {
                target: Some(tile.target.clone()),
                mode: tile.count_mode,
                required_count: tile.required_count,
                points: tile.points,
                label: tile.label.clone(),
            },
            None => blank(self.carry),
        };
    }
}

fn blank((required_count, points): (i32, i32)) -> Pending {
    Pending {
        target: None,
        mode: CountMode::Total,
        required_count,
        points,
        label: None,
    }
}

/// The key that identifies a target in the picker.
pub fn key_of(target: &Target) -> Key {
    (target.is_set(), target.id())
}

/// The select menu value for a target: `i:12` for an item and `s:3` for an item set.
pub fn target_value(target: &Target) -> String {
    let (is_set, id) = key_of(target);
    format!("{}:{id}", if is_set { 's' } else { 'i' })
}

/// Reads a select menu value written by [`target_value`].
pub fn parse_value(value: &str) -> Option<Key> {
    let (kind, id) = value.split_once(':')?;
    let is_set = match kind {
        "i" => false,
        "s" => true,
        _ => return None,
    };
    Some((is_set, id.parse().ok()?))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::bingo;

    fn item(id: i64, name: &str) -> Target {
        Target::Item {
            id,
            name: name.to_string(),
        }
    }

    fn set(id: i64, name: &str, size: i64) -> Target {
        Target::Set {
            id,
            name: name.to_string(),
            size,
        }
    }

    fn tile(row: i32, column: i32, target: Target) -> Tile {
        Tile {
            id: 1,
            row,
            column,
            target,
            count_mode: CountMode::Total,
            required_count: 3,
            points: 4,
            label: None,
        }
    }

    fn editor(tiles: Vec<Tile>, resume: bool) -> Editor {
        let bingo = Bingo {
            board_rows: 2,
            board_columns: 3,
            ..bingo()
        };
        Editor::new(bingo, tiles, resume)
    }

    #[test]
    fn values_round_trip_and_keep_items_and_sets_apart() {
        assert_eq!(target_value(&item(12, "a")), "i:12");
        assert_eq!(target_value(&set(3, "b", 2)), "s:3");
        assert_eq!(parse_value("i:12"), Some((false, 12)));
        assert_eq!(parse_value("s:3"), Some((true, 3)));
    }

    #[test]
    fn malformed_values_are_ignored() {
        for value in ["", "12", "x:1", "i:", "i:abc", "s:1:2"] {
            assert_eq!(parse_value(value), None, "{value}");
        }
    }

    #[test]
    fn a_new_board_starts_on_the_first_cell_with_default_values() {
        let editor = editor(vec![], false);

        assert_eq!(editor.cells(), 6);
        assert_eq!(editor.cursor_cell(), (0, 0));
        assert_eq!(editor.position(), 1);
        assert_eq!(editor.pending.required_count, 1);
        assert_eq!(editor.pending.points, 1);
        assert!(editor.pending.target.is_none());
        assert!(!editor.is_dirty());
    }

    #[test]
    fn resuming_starts_on_the_first_empty_cell() {
        let tiles = vec![tile(0, 0, item(1, "a")), tile(0, 1, item(2, "b"))];

        let resumed = editor(tiles.clone(), true);
        let fresh = editor(tiles, false);

        assert_eq!(resumed.cursor_cell(), (0, 2));
        assert_eq!(fresh.cursor_cell(), (0, 0));
        assert_eq!(resumed.filled(), 2);
    }

    #[test]
    fn resuming_a_full_board_starts_on_the_first_cell() {
        let tiles = (0..6)
            .map(|index| tile(index / 3, index % 3, item(1, "a")))
            .collect();

        assert_eq!(editor(tiles, true).cursor_cell(), (0, 0));
    }

    #[test]
    fn a_stored_tile_loads_into_the_pending_values() {
        let editor = editor(vec![tile(0, 0, item(1, "Bandos hilt"))], false);

        assert_eq!(editor.pending.target, Some(item(1, "Bandos hilt")));
        assert_eq!(editor.pending.required_count, 3);
        assert!(!editor.is_dirty());
    }

    #[test]
    fn picking_and_typing_make_the_cell_dirty() {
        let mut editor = editor(vec![], false);

        editor.pick(item(1, "Bandos hilt"));
        assert!(editor.is_dirty());

        let mut stored = editor_with_tile();
        stored.apply_form(9, 4, None);
        assert!(stored.is_dirty());
    }

    fn editor_with_tile() -> Editor {
        editor(vec![tile(0, 0, item(1, "Bandos hilt"))], false)
    }

    #[test]
    fn moving_drops_unsaved_changes_and_stops_at_the_edges() {
        let mut editor = editor(vec![], false);
        editor.pick(item(1, "a"));

        assert!(!editor.previous());
        assert!(editor.next());
        assert!(editor.pending.target.is_none());
        assert!(editor.previous());
        assert!(editor.pending.target.is_none());
        for _ in 0..10 {
            editor.next();
        }
        assert!(editor.at_last_cell());
        assert!(!editor.next());
        assert_eq!(editor.cursor_cell(), (1, 2));
    }

    #[test]
    fn jumping_uses_one_based_cells_and_refuses_ones_off_the_board() {
        let mut editor = editor(vec![], false);

        assert!(editor.jump(2, 3).is_ok());
        assert_eq!(editor.cursor_cell(), (1, 2));
        assert!(
            editor
                .jump(3, 1)
                .unwrap_err()
                .contains("2 rows and 3 columns")
        );
        assert_eq!(editor.cursor_cell(), (1, 2));
    }

    #[test]
    fn building_needs_a_pick_and_applies_the_count_rules() {
        let mut editor = editor(vec![], false);
        assert!(editor.build().unwrap_err().contains("Pick a drop"));

        editor.pick(set(2, "Hilts", 4));
        editor.toggle_mode();
        editor.apply_form(5, 1, None);
        assert!(editor.build().unwrap_err().contains("only 4 different"));

        editor.apply_form(4, 2, Some("Hunt".to_string()));
        let built = editor.build().unwrap();
        assert_eq!(built.count_mode, CountMode::Distinct);
        assert_eq!((built.row, built.column), (0, 0));
        assert_eq!((built.required_count, built.points), (4, 2));
        assert_eq!(built.label.as_deref(), Some("Hunt"));
    }

    #[test]
    fn the_mode_only_toggles_for_sets_and_picking_an_item_resets_it() {
        let mut editor = editor(vec![], false);
        editor.pick(item(1, "a"));
        editor.toggle_mode();
        assert_eq!(editor.pending.mode, CountMode::Total);

        editor.pick(set(2, "b", 3));
        editor.toggle_mode();
        assert_eq!(editor.pending.mode, CountMode::Distinct);

        editor.pick(item(1, "a"));
        assert_eq!(editor.pending.mode, CountMode::Total);
    }

    #[test]
    fn saving_records_the_tile_and_carries_its_numbers_to_the_next_cell() {
        let mut editor = editor(vec![], false);
        editor.pick(item(1, "a"));
        editor.apply_form(7, 2, None);

        editor.saved(tile(0, 0, item(1, "a")));
        editor.next();

        assert_eq!(editor.filled(), 1);
        assert_eq!(editor.pending.required_count, 3);
        assert_eq!(editor.pending.points, 4);
        assert!(editor.pending.target.is_none());
    }

    #[test]
    fn clearing_empties_the_cell_and_the_pending_values() {
        let mut editor = editor_with_tile();

        editor.cleared();

        assert_eq!(editor.filled(), 0);
        assert!(editor.existing().is_none());
        assert!(editor.pending.target.is_none());
    }

    #[test]
    fn the_preview_marks_the_cursor_and_shows_labels_or_names() {
        let mut labelled = tile(0, 1, item(2, "Armadyl hilt"));
        labelled.label = Some("Hunt".to_string());
        let mut editor = editor(vec![tile(0, 0, item(1, "Bandos hilt")), labelled], true);
        editor.pick(item(5, "Core"));

        let preview = editor.preview_cells();

        assert_eq!(preview[0].as_deref(), Some("Bandos hilt"));
        assert_eq!(preview[1].as_deref(), Some("Hunt"));
        assert_eq!(preview[2].as_deref(), Some(">Core"));
        assert_eq!(preview[3], None);
    }

    #[test]
    fn an_unpicked_cursor_cell_shows_a_question_mark() {
        assert_eq!(
            editor(vec![], false).preview_cells()[0].as_deref(),
            Some(">?")
        );
    }
}
