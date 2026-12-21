use crate::db::count_mode::CountMode;
use crate::db::tiles::{NewTile, Target, Tile};

const MAX_LABEL_CHARS: usize = 100;
const MAX_COUNT: i64 = 100_000;
const DEFAULT_COUNT: i32 = 1;

/// Which kind of target the admin named. Exactly one of item and item set may be given.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TargetChoice<'a> {
    Item(&'a str),
    Set(&'a str),
}

/// Where an edited tile gets its target from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TargetSource<'a> {
    LookUp(TargetChoice<'a>),
    Keep(Target),
}

/// What to do with a tile's label.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LabelChange {
    Keep,
    Set(Option<String>),
}

/// The options of `/tile edit` exactly as typed, before any checking.
///
/// Every option except the cell is optional. A missing option keeps the tile's current value, or
/// the default when the cell is empty. Discord already stops numbers outside the `min` and `max` set
/// on the command's options, and [`TileEdit::check`] repeats those limits so the rules hold
/// however the request arrives. The upper limit of a row or column depends on the chosen bingo,
/// so only `check` can enforce it.
#[derive(Debug, Clone, Copy)]
pub struct TileEdit<'a> {
    pub row: i64,
    pub column: i64,
    pub required_count: Option<i64>,
    pub item: Option<&'a str>,
    pub item_set: Option<&'a str>,
    pub mode: Option<CountMode>,
    pub label: Option<&'a str>,
    pub detail: Option<&'a str>,
}

/// An edit that passed every check that needs no database.
///
/// Turn it into a [`NewTile`] with [`EditDraft::into_new_tile`] once the target is known.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EditDraft<'a> {
    pub row: i32,
    pub column: i32,
    choice: Option<TargetChoice<'a>>,
    required_count: Option<i32>,
    mode: Option<CountMode>,
    label: LabelChange,
    detail: LabelChange,
}

impl<'a> TileEdit<'a> {
    /// Checks everything that does not need the database.
    ///
    /// Row and column are one-based and converted to the zero-based cell the table stores.
    /// Errors are written for the admin who typed the values and state the limit that was broken.
    pub fn check(&self, board_rows: i32, board_columns: i32) -> Result<EditDraft<'a>, String> {
        let (row, column) = cell_of(self.row, self.column, board_rows, board_columns)?;
        let label = match self.label {
            None => LabelChange::Keep,
            Some(text) => LabelChange::Set(clean_label(text)?),
        };
        let detail = match self.detail {
            None => LabelChange::Keep,
            Some(text) => LabelChange::Set(clean_detail(text)?),
        };
        Ok(EditDraft {
            row,
            column,
            choice: choose_target(self.item, self.item_set)?,
            required_count: self
                .required_count
                .map(|value| bounded(value, 1, "The required count"))
                .transpose()?,
            mode: self.mode,
            label,
            detail,
        })
    }
}

impl<'a> EditDraft<'a> {
    /// Where this edit's target comes from: a name to look up, or the tile's current target.
    ///
    /// # Errors
    /// An empty cell has no current target, so naming one is required.
    pub fn target_source(&self, existing: Option<&Tile>) -> Result<TargetSource<'a>, String> {
        match (self.choice, existing) {
            (Some(choice), _) => Ok(TargetSource::LookUp(choice)),
            (None, Some(tile)) => Ok(TargetSource::Keep(tile.target.clone())),
            (None, None) => Err(
                "That cell is empty, so give an `item` or an `item_set` to place there."
                    .to_string(),
            ),
        }
    }

    /// Builds the tile to store from this edit, the tile it changes and the final target.
    ///
    /// Anything not given keeps the existing tile's value, or the default for an empty cell. A
    /// single item can only be counted in total. An item set keeps its count mode, which defaults
    /// to total, and a distinct count cannot ask for more different items than the set holds.
    /// That limit is only checked here, which stays correct because an item set never changes
    /// after it is created.
    pub fn into_new_tile(
        self,
        bingo_id: i64,
        existing: Option<&Tile>,
        target: &Target,
    ) -> Result<NewTile, String> {
        let required_count = self
            .required_count
            .or(existing.map(|tile| tile.required_count))
            .unwrap_or(DEFAULT_COUNT);
        let label = match self.label {
            LabelChange::Keep => existing.and_then(|tile| tile.label.clone()),
            LabelChange::Set(label) => label,
        };
        let detail = match self.detail {
            LabelChange::Keep => existing.and_then(|tile| tile.detail.clone()),
            LabelChange::Set(detail) => detail,
        };
        let count_mode = count_mode_for(
            target,
            self.mode,
            existing.map(|tile| tile.count_mode),
            required_count,
        )?;
        let (item_id, item_set_id) = target.ids();
        Ok(NewTile {
            bingo_id,
            row: self.row,
            column: self.column,
            item_id,
            item_set_id,
            count_mode,
            required_count,
            label,
            detail,
            art: None,
        })
    }
}

/// Converts a one-based row and column typed by an admin into zero-based board coordinates.
///
/// Errors state the board's size.
pub fn cell_of(
    row: i64,
    column: i64,
    board_rows: i32,
    board_columns: i32,
) -> Result<(i32, i32), String> {
    let zero_based =
        |value: i64, size: i32| (value >= 1 && value <= i64::from(size)).then(|| value as i32 - 1);
    match (
        zero_based(row, board_rows),
        zero_based(column, board_columns),
    ) {
        (Some(row), Some(column)) => Ok((row, column)),
        _ => Err(format!(
            "The board has {board_rows} rows and {board_columns} columns, so row must be 1 to {board_rows} and column 1 to {board_columns}."
        )),
    }
}

/// What the board editor's form sets on a tile.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TileForm {
    pub required_count: i32,
    pub label: Option<String>,
    pub detail: Option<String>,
}

/// Reads the form of the board editor: drops needed, an optional label and an optional detail
/// line.
///
/// The count must be a whole number of at least 1. A blank label or detail means none, so
/// emptying a field removes it from the tile. Errors name the field that is wrong.
pub fn parse_tile_form(count: &str, label: &str, detail: &str) -> Result<TileForm, String> {
    let value = count
        .trim()
        .parse::<i64>()
        .map_err(|_| "The required count must be a whole number.".to_string())?;
    Ok(TileForm {
        required_count: bounded(value, 1, "The required count")?,
        label: clean_label(label)?,
        detail: clean_detail(detail)?,
    })
}

/// Reads a cell typed or chosen in `/tile set`, such as `R2 C3`, `r2c3`, `2,3` or `2 3`.
///
/// Returns the one-based row and column, or `None` unless the text holds exactly two numbers.
/// Whether the cell is on the board is checked later with [`cell_of`].
pub fn parse_cell(text: &str) -> Option<(i64, i64)> {
    let numbers: Vec<i64> = text
        .split(|character: char| !character.is_ascii_digit())
        .filter(|part| !part.is_empty())
        .map(str::parse)
        .collect::<Result<_, _>>()
        .ok()?;
    match numbers.as_slice() {
        [row, column] => Some((*row, *column)),
        _ => None,
    }
}

/// Reads a typed cell such as `R2 C3` and checks it is on a board of this size, returning
/// zero-based coordinates.
///
/// # Errors
/// Returns a message for the admin when the text is not a cell or the cell is off the board.
pub fn board_cell(text: &str, board_rows: i32, board_columns: i32) -> Result<(i32, i32), String> {
    let (row, column) = parse_cell(text).ok_or_else(|| {
        format!(
            "**{}** is not a cell. Type it like `R2 C3` or `2,3`.",
            text.trim()
        )
    })?;
    cell_of(row, column, board_rows, board_columns)
}

/// The drop named in `/tile set`: an item or an item set chosen from the suggestions, or text the
/// admin typed without choosing one, which may name either.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DropName<'a> {
    Item(&'a str),
    Set(&'a str),
    Either(&'a str),
}

const ITEM_DROP_PREFIX: &str = "item:";
const SET_DROP_PREFIX: &str = "set:";

/// The value a `/tile set` drop suggestion submits for a target, such as `item:Bandos hilt`.
pub fn drop_value(target: &Target) -> String {
    let prefix = if target.is_set() {
        SET_DROP_PREFIX
    } else {
        ITEM_DROP_PREFIX
    };
    format!("{prefix}{}", target.name())
}

/// Reads a drop value written by [`drop_value`], or plain typed text.
pub fn parse_drop(value: &str) -> DropName<'_> {
    if let Some(name) = value.strip_prefix(ITEM_DROP_PREFIX) {
        DropName::Item(name)
    } else if let Some(name) = value.strip_prefix(SET_DROP_PREFIX) {
        DropName::Set(name)
    } else {
        DropName::Either(value)
    }
}

/// Checks the amount and label given to `/tile set`, filling in the defaults.
///
/// A missing count is 1 and a missing or blank label means none. Errors state the limit that was
/// broken.
pub fn check_tile_values(
    required_count: Option<i64>,
    label: Option<&str>,
) -> Result<(i32, Option<String>), String> {
    Ok((
        required_count
            .map(|value| bounded(value, 1, "The required count"))
            .transpose()?
            .unwrap_or(DEFAULT_COUNT),
        label.map(clean_label).transpose()?.flatten(),
    ))
}

/// Builds the tile to store for a cell from a chosen target and the typed values.
///
/// `mode` only matters for an item set, where a distinct count cannot ask for more different
/// items than the set holds. A single item is always counted in total.
pub fn new_tile_for(
    bingo_id: i64,
    cell: (i32, i32),
    target: &Target,
    mode: CountMode,
    required_count: i32,
    label: Option<String>,
) -> Result<NewTile, String> {
    let chosen = target.is_set().then_some(mode);
    let count_mode = count_mode_for(target, chosen, None, required_count)?;
    let (item_id, item_set_id) = target.ids();
    Ok(NewTile {
        bingo_id,
        row: cell.0,
        column: cell.1,
        item_id,
        item_set_id,
        count_mode,
        required_count,
        label,
        detail: None,
        art: None,
    })
}

/// Checks a number against `min` and [`MAX_COUNT`] and converts it to the stored `i32`.
fn bounded(value: i64, min: i64, what: &str) -> Result<i32, String> {
    if !(min..=MAX_COUNT).contains(&value) {
        return Err(format!("{what} must be between {min} and {MAX_COUNT}."));
    }
    i32::try_from(value).map_err(|_| format!("{what} is out of range."))
}

/// Picks the target from the two optional options. Naming both is refused.
fn choose_target<'a>(
    item: Option<&'a str>,
    item_set: Option<&'a str>,
) -> Result<Option<TargetChoice<'a>>, String> {
    match (item, item_set) {
        (Some(item), None) => Ok(Some(TargetChoice::Item(item))),
        (None, Some(set)) => Ok(Some(TargetChoice::Set(set))),
        (None, None) => Ok(None),
        (Some(_), Some(_)) => Err("Give an item or an item set, not both.".to_string()),
    }
}

/// Decides the count mode for a target, or explains why the combination is not allowed.
///
/// `chosen` is what the admin asked for and `current` is what the tile has now. Only a chosen
/// distinct mode is refused for a single item, so editing a set tile into an item tile quietly
/// goes back to total.
fn count_mode_for(
    target: &Target,
    chosen: Option<CountMode>,
    current: Option<CountMode>,
    required_count: i32,
) -> Result<CountMode, String> {
    match target {
        Target::Item { .. } => {
            if chosen == Some(CountMode::Distinct) {
                return Err(
                    "A tile on a single item can only count the total. Use an item set for a distinct count."
                        .to_string(),
                );
            }
            Ok(CountMode::Total)
        }
        Target::Set { name, size, .. } => {
            let mode = chosen.or(current).unwrap_or(CountMode::Total);
            if mode == CountMode::Distinct && i64::from(required_count) > *size {
                return Err(format!(
                    "**{name}** holds only {size} different items, so a distinct count cannot ask for {required_count}."
                ));
            }
            Ok(mode)
        }
    }
}

/// Cleans a tile's detail line like a label: spaces collapsed, blank meaning none, at most 100
/// characters.
pub fn clean_detail(input: &str) -> Result<Option<String>, String> {
    clean_label(input)
        .map_err(|_| format!("The detail can be at most {MAX_LABEL_CHARS} characters."))
}

/// Trims a tile label and collapses runs of spaces. A blank label means no label.
fn clean_label(input: &str) -> Result<Option<String>, String> {
    let label = input.split_whitespace().collect::<Vec<_>>().join(" ");
    if label.is_empty() {
        return Ok(None);
    }
    if label.chars().count() > MAX_LABEL_CHARS {
        return Err(format!(
            "The label can be at most {MAX_LABEL_CHARS} characters."
        ));
    }
    Ok(Some(label))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item() -> Target {
        Target::Item {
            id: 1,
            name: "Bandos hilt".to_string(),
        }
    }

    fn set(size: i64) -> Target {
        Target::Set {
            id: 2,
            name: "Hilts".to_string(),
            size,
        }
    }

    fn stored(target: Target, mode: CountMode) -> Tile {
        Tile {
            id: 7,
            row: 1,
            column: 2,
            target,
            count_mode: mode,
            required_count: 3,
            label: Some("Old".to_string()),
            detail: None,
            art: None,
        }
    }

    #[test]
    fn an_edit_keeps_the_detail_unless_given_and_blank_removes_it() {
        let mut existing = stored(item(), CountMode::Total);
        existing.detail = Some("Hard mode".to_string());

        let kept = edit()
            .check(5, 5)
            .unwrap()
            .into_new_tile(1, Some(&existing), &item())
            .unwrap();
        let removed = TileEdit {
            detail: Some("  "),
            ..edit()
        }
        .check(5, 5)
        .unwrap()
        .into_new_tile(1, Some(&existing), &item())
        .unwrap();

        assert_eq!(kept.detail.as_deref(), Some("Hard mode"));
        assert_eq!(removed.detail, None);
        assert!(clean_detail(&"x".repeat(101)).is_err());
    }

    fn edit() -> TileEdit<'static> {
        TileEdit {
            row: 2,
            column: 3,
            required_count: None,
            item: None,
            item_set: None,
            mode: None,
            label: None,
            detail: None,
        }
    }

    #[test]
    fn cells_convert_from_one_based_to_zero_based() {
        assert_eq!(cell_of(1, 1, 5, 5), Ok((0, 0)));
        assert_eq!(cell_of(5, 3, 5, 5), Ok((4, 2)));
    }

    #[test]
    fn cells_outside_the_board_are_refused_with_its_size() {
        for (row, column) in [(0, 1), (1, 0), (6, 1), (1, 6), (i64::MAX, 1)] {
            let error = cell_of(row, column, 5, 5).unwrap_err();
            assert!(error.contains("5 rows and 5 columns"));
        }
    }

    #[test]
    fn a_non_square_board_checks_each_axis_separately() {
        assert!(cell_of(2, 4, 2, 4).is_ok());
        assert!(cell_of(3, 4, 2, 4).is_err());
        assert!(cell_of(2, 5, 2, 4).is_err());
    }

    #[test]
    fn naming_both_an_item_and_a_set_is_refused() {
        let mut asked = edit();
        asked.item = Some("a");
        asked.item_set = Some("b");

        assert!(asked.check(5, 5).unwrap_err().contains("not both"));
    }

    #[test]
    fn counts_outside_their_range_are_refused() {
        for count in [0, -1, 100_001, i64::MAX] {
            let mut asked = edit();
            asked.required_count = Some(count);
            assert!(asked.check(5, 5).unwrap_err().contains("required count"));
        }
        let mut asked = edit();
        asked.required_count = Some(100_000);
        assert!(asked.check(5, 5).is_ok());
    }

    #[test]
    fn an_empty_cell_needs_a_target_and_gets_the_defaults() {
        let bare = edit().check(5, 5).unwrap();
        assert!(bare.target_source(None).is_err());

        let mut asked = edit();
        asked.item = Some("Bandos hilt");
        let draft = asked.check(5, 5).unwrap();
        assert_eq!(
            draft.target_source(None),
            Ok(TargetSource::LookUp(TargetChoice::Item("Bandos hilt")))
        );
        let tile = draft.into_new_tile(9, None, &item()).unwrap();
        assert_eq!((tile.row, tile.column), (1, 2));
        assert_eq!(tile.required_count, 1);
        assert_eq!(tile.label, None);
        assert_eq!(tile.count_mode, CountMode::Total);
        assert_eq!((tile.item_id, tile.item_set_id), (Some(1), None));
    }

    #[test]
    fn an_edit_with_nothing_given_keeps_the_existing_tile() {
        let existing = stored(item(), CountMode::Total);
        let draft = edit().check(5, 5).unwrap();

        assert_eq!(
            draft.target_source(Some(&existing)),
            Ok(TargetSource::Keep(existing.target.clone()))
        );
        let tile = draft
            .into_new_tile(9, Some(&existing), &existing.target)
            .unwrap();
        assert_eq!(tile.required_count, 3);
        assert_eq!(tile.label.as_deref(), Some("Old"));
    }

    #[test]
    fn given_values_replace_the_existing_ones() {
        let existing = stored(item(), CountMode::Total);
        let mut asked = edit();
        asked.required_count = Some(8);
        asked.label = Some("  New   label ");

        let tile = asked
            .check(5, 5)
            .unwrap()
            .into_new_tile(9, Some(&existing), &existing.target)
            .unwrap();

        assert_eq!(tile.required_count, 8);
        assert_eq!(tile.label.as_deref(), Some("New label"));
    }

    #[test]
    fn a_blank_label_removes_the_label() {
        let existing = stored(item(), CountMode::Total);
        let mut asked = edit();
        asked.label = Some("   ");

        let tile = asked
            .check(5, 5)
            .unwrap()
            .into_new_tile(9, Some(&existing), &existing.target)
            .unwrap();

        assert_eq!(tile.label, None);
    }

    #[test]
    fn a_single_item_is_always_counted_in_total() {
        let draft = |mode| {
            let mut asked = edit();
            asked.item = Some("x");
            asked.mode = mode;
            asked.check(5, 5).unwrap()
        };

        assert_eq!(
            draft(None)
                .into_new_tile(1, None, &item())
                .unwrap()
                .count_mode,
            CountMode::Total
        );
        assert!(
            draft(Some(CountMode::Distinct))
                .into_new_tile(1, None, &item())
                .is_err()
        );
    }

    #[test]
    fn a_set_keeps_its_mode_and_defaults_to_total() {
        let existing = stored(set(4), CountMode::Distinct);
        let kept = edit()
            .check(5, 5)
            .unwrap()
            .into_new_tile(1, Some(&existing), &existing.target)
            .unwrap();
        let mut asked = edit();
        asked.item_set = Some("Hilts");
        let fresh = asked
            .check(5, 5)
            .unwrap()
            .into_new_tile(1, None, &set(4))
            .unwrap();

        assert_eq!(kept.count_mode, CountMode::Distinct);
        assert_eq!(fresh.count_mode, CountMode::Total);
    }

    #[test]
    fn changing_a_distinct_set_tile_to_an_item_goes_back_to_total() {
        let existing = stored(set(4), CountMode::Distinct);
        let mut asked = edit();
        asked.item = Some("Bandos hilt");

        let tile = asked
            .check(5, 5)
            .unwrap()
            .into_new_tile(1, Some(&existing), &item())
            .unwrap();

        assert_eq!(tile.count_mode, CountMode::Total);
    }

    #[test]
    fn a_distinct_count_cannot_exceed_the_set_size() {
        let mut asked = edit();
        asked.item_set = Some("Hilts");
        asked.mode = Some(CountMode::Distinct);
        asked.required_count = Some(4);
        assert!(
            asked
                .check(5, 5)
                .unwrap()
                .into_new_tile(1, None, &set(4))
                .is_ok()
        );

        asked.required_count = Some(5);
        let error = asked
            .check(5, 5)
            .unwrap()
            .into_new_tile(1, None, &set(4))
            .unwrap_err();
        assert!(error.contains("only 4 different items"));
    }

    #[test]
    fn raising_the_count_past_the_set_size_is_caught_on_a_distinct_tile() {
        let existing = stored(set(4), CountMode::Distinct);
        let mut asked = edit();
        asked.required_count = Some(9);

        let result = asked
            .check(5, 5)
            .unwrap()
            .into_new_tile(1, Some(&existing), &existing.target);

        assert!(result.is_err());
    }

    #[test]
    fn an_overlong_label_is_refused() {
        let mut asked = edit();
        let long = "x".repeat(101);
        asked.label = Some(&long);
        assert!(asked.check(5, 5).is_err());
        let fits = "x".repeat(100);
        asked.label = Some(&fits);
        assert!(asked.check(5, 5).is_ok());
    }

    #[test]
    fn the_editor_form_is_read_and_bounded() {
        assert_eq!(
            parse_tile_form(" 2 ", "  Hilt  hunt ", " General  Graardor "),
            Ok(TileForm {
                required_count: 2,
                label: Some("Hilt hunt".to_string()),
                detail: Some("General Graardor".to_string()),
            })
        );
        assert_eq!(
            parse_tile_form("1", "", "  "),
            Ok(TileForm {
                required_count: 1,
                label: None,
                detail: None,
            })
        );
        assert!(
            parse_tile_form("0", "", "")
                .unwrap_err()
                .contains("required count")
        );
        assert!(
            parse_tile_form("two", "", "")
                .unwrap_err()
                .contains("whole number")
        );
        assert!(parse_tile_form("100001", "", "").is_err());
        assert!(
            parse_tile_form("1", &"x".repeat(101), "")
                .unwrap_err()
                .contains("label")
        );
        assert!(
            parse_tile_form("1", "", &"x".repeat(101))
                .unwrap_err()
                .contains("detail")
        );
    }

    #[test]
    fn cells_are_read_in_any_common_spelling() {
        for text in ["R2 C3", "r2c3", "2,3", "2 3", " row 2, column 3 "] {
            assert_eq!(parse_cell(text), Some((2, 3)), "{text}");
        }
        for text in ["", "R2", "1 2 3", "R99999999999999999999 C1"] {
            assert_eq!(parse_cell(text), None, "{text}");
            assert!(
                board_cell(text, 5, 5)
                    .unwrap_err()
                    .contains("is not a cell")
            );
        }
    }

    #[test]
    fn drop_values_round_trip_and_typed_text_can_be_either() {
        assert_eq!(drop_value(&item()), "item:Bandos hilt");
        assert_eq!(drop_value(&set(4)), "set:Hilts");
        assert_eq!(
            parse_drop("item:Bandos hilt"),
            DropName::Item("Bandos hilt")
        );
        assert_eq!(parse_drop("set:Hilts"), DropName::Set("Hilts"));
        assert_eq!(parse_drop("bandos"), DropName::Either("bandos"));
    }

    #[test]
    fn tile_values_default_to_a_count_of_one_and_are_bounded() {
        assert_eq!(check_tile_values(None, None), Ok((1, None)));
        assert_eq!(
            check_tile_values(Some(3), Some("  Hilt  hunt ")),
            Ok((3, Some("Hilt hunt".to_string())))
        );
        assert_eq!(check_tile_values(None, Some("   ")), Ok((1, None)));
        assert!(
            check_tile_values(Some(0), None)
                .unwrap_err()
                .contains("required count")
        );
    }

    #[test]
    fn a_tile_for_a_cell_applies_the_count_rules() {
        let single = new_tile_for(9, (1, 2), &item(), CountMode::Distinct, 2, None).unwrap();
        assert_eq!(single.count_mode, CountMode::Total);
        assert_eq!((single.row, single.column, single.bingo_id), (1, 2, 9));

        let distinct = new_tile_for(9, (0, 0), &set(4), CountMode::Distinct, 4, None).unwrap();
        assert_eq!(distinct.count_mode, CountMode::Distinct);
        assert_eq!((distinct.item_id, distinct.item_set_id), (None, Some(2)));
        assert!(new_tile_for(9, (0, 0), &set(4), CountMode::Distinct, 5, None).is_err());
    }
}
