use serde::{Deserialize, Serialize};

use crate::assets::clean_name;
use crate::commands::tile::input::{
    cell_of, check_tile_values, clean_detail, new_tile_for, parse_cell,
};
use crate::commands::tile::messages::cell_label;
use crate::db::catalog::Catalog;
use crate::db::count_mode::CountMode;
use crate::db::tile_art::{ArtPiece, MAX_ART};
use crate::db::tiles::{NewTile, Target, Tile};

/// The longest wiki file name accepted as an icon.
const MAX_ICON_NAME_CHARS: usize = 100;

/// The only version of the board JSON format so far.
pub const FORMAT_VERSION: u32 = 1;

/// The most problems listed in one reply before the rest are only counted.
pub const MAX_PROBLEMS_SHOWN: usize = 15;

/// A whole board as JSON, as `/board create` reads it and `/board export` writes it.
///
/// Unknown fields are refused so a misspelt key is reported instead of silently ignored.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BoardFile {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<u32>,
    pub tiles: Vec<TileSpec>,
}

/// One tile of a [`BoardFile`]. Exactly one of `item` and `set` must be given.
///
/// `detail` is a second line under the name. `art` replaces the default pictures with up to five
/// wiki icons (a plain name, such as `"Bandos hilt"`) or uploaded images (`{"image": "name"}`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TileSpec {
    pub cell: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub item: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub set: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub count: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode: Option<ModeSpec>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub art: Option<Vec<ArtSpec>>,
}

/// One picture in a tile's `art`: a wiki icon by name, written as a plain string or as
/// `{"icon": "name"}`, or an uploaded image as `{"image": "name"}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum ArtSpec {
    Icon(String),
    Piece(ArtPiece),
}

impl ArtSpec {
    /// The art piece this names.
    fn piece(&self) -> ArtPiece {
        match self {
            ArtSpec::Icon(name) => ArtPiece::Icon(name.clone()),
            ArtSpec::Piece(piece) => piece.clone(),
        }
    }

    /// How a stored art piece is written: icons as plain names, images as `{"image": …}`.
    fn of(piece: &ArtPiece) -> ArtSpec {
        match piece {
            ArtPiece::Icon(name) => ArtSpec::Icon(name.clone()),
            ArtPiece::Image(_) => ArtSpec::Piece(piece.clone()),
        }
    }
}

/// How a set tile counts, spelt as in the JSON.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ModeSpec {
    Total,
    Distinct,
}

impl From<ModeSpec> for CountMode {
    fn from(mode: ModeSpec) -> Self {
        match mode {
            ModeSpec::Total => CountMode::Total,
            ModeSpec::Distinct => CountMode::Distinct,
        }
    }
}

/// A tile ready to save, with its target resolved so it can also be previewed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlannedTile {
    pub new: NewTile,
    pub target: Target,
}

impl PlannedTile {
    /// The tile as the board display shows it. It has no id yet, so the id is 0.
    pub fn preview(&self) -> Tile {
        Tile {
            id: 0,
            row: self.new.row,
            column: self.new.column,
            target: self.target.clone(),
            count_mode: self.new.count_mode,
            required_count: self.new.required_count,
            label: self.new.label.clone(),
            detail: self.new.detail.clone(),
            art: self.new.art.clone(),
        }
    }
}

/// Reads the JSON text of a board. A syntax or shape error keeps serde's line and column.
pub fn parse(text: &str) -> Result<BoardFile, String> {
    serde_json::from_str(text.trim_start_matches('\u{feff}'))
        .map_err(|error| format!("The JSON could not be read: {error}."))
}

/// Checks every tile of a board file against the board size and the catalog, and resolves each to
/// a tile to save.
///
/// Every problem is collected instead of stopping at the first, each naming its tile, so one reply
/// can list everything to fix. Item names match an item's name or its Adventurer's Log spelling and
/// set names match a set's name, ignoring case and surrounding spaces; an unknown name comes with
/// the closest stored name when one is near.
pub fn plan(
    file: &BoardFile,
    bingo_id: i64,
    rows: i32,
    columns: i32,
    catalog: &Catalog,
) -> Result<Vec<PlannedTile>, Vec<String>> {
    let mut problems = Vec::new();
    if let Some(version) = file.version
        && version != FORMAT_VERSION
    {
        problems.push(format!(
            "`version` is {version}, but only version {FORMAT_VERSION} is understood."
        ));
    }
    if file.tiles.is_empty() {
        problems.push("`tiles` is empty, so there is nothing to build.".to_string());
    }

    let mut taken: Vec<Option<usize>> = vec![None; (rows.max(0) * columns.max(0)) as usize];
    let mut planned = Vec::new();
    for (index, spec) in file.tiles.iter().enumerate() {
        let name = tile_name(index, spec);
        match plan_tile(spec, bingo_id, rows, columns, catalog) {
            Ok(tile) => {
                let slot = (tile.new.row * columns + tile.new.column) as usize;
                if let Some(first) = taken[slot] {
                    problems.push(format!(
                        "{name}: {} is already used by tile {}.",
                        cell_label(tile.new.row, tile.new.column),
                        first + 1
                    ));
                } else {
                    taken[slot] = Some(index);
                    planned.push(tile);
                }
            }
            Err(message) => problems.push(format!("{name}: {message}")),
        }
    }

    if problems.is_empty() {
        planned.sort_by_key(|tile| (tile.new.row, tile.new.column));
        Ok(planned)
    } else {
        Err(problems)
    }
}

/// How a problem names its tile: its position in the list and the cell as written.
fn tile_name(index: usize, spec: &TileSpec) -> String {
    let cell = spec.cell.trim();
    if cell.is_empty() {
        format!("Tile {}", index + 1)
    } else {
        format!("Tile {} (`{cell}`)", index + 1)
    }
}

/// Checks and resolves one tile.
fn plan_tile(
    spec: &TileSpec,
    bingo_id: i64,
    rows: i32,
    columns: i32,
    catalog: &Catalog,
) -> Result<PlannedTile, String> {
    let (row, column) = parse_cell(&spec.cell).ok_or_else(|| {
        "`cell` must name a row and a column, such as `R2 C3` or `2,3`.".to_string()
    })?;
    let cell = cell_of(row, column, rows, columns)?;
    let target = match (&spec.item, &spec.set) {
        (Some(item), None) => find_item(catalog, item)?,
        (None, Some(set)) => find_set(catalog, set)?,
        (Some(_), Some(_)) => return Err("give `item` or `set`, not both.".to_string()),
        (None, None) => return Err("give an `item` or a `set` to collect.".to_string()),
    };
    if !target.is_set() && spec.mode == Some(ModeSpec::Distinct) {
        return Err(
            "`mode` `distinct` is only for sets; a single item always counts the total."
                .to_string(),
        );
    }
    let (required_count, label) = check_tile_values(spec.count, spec.label.as_deref())?;
    let mode = spec.mode.map(CountMode::from).unwrap_or(CountMode::Total);
    let mut new = new_tile_for(bingo_id, cell, &target, mode, required_count, label)?;
    new.detail = spec
        .detail
        .as_deref()
        .map(clean_detail)
        .transpose()?
        .flatten();
    new.art = spec.art.as_deref().map(check_art).transpose()?;
    Ok(PlannedTile { new, target })
}

/// Checks a tile's `art`: one to [`MAX_ART`] pieces, icon names that are not blank, and image names
/// an upload could have. Whether each exists is only known when the picture is drawn, so a missing
/// one is a warning in the preview, not a problem here.
fn check_art(art: &[ArtSpec]) -> Result<Vec<ArtPiece>, String> {
    if art.is_empty() || art.len() > MAX_ART {
        return Err(format!("`art` must list 1 to {MAX_ART} pictures."));
    }
    art.iter()
        .map(|spec| match spec.piece() {
            ArtPiece::Icon(name) => {
                let name = name.trim().to_string();
                if name.is_empty() || name.chars().count() > MAX_ICON_NAME_CHARS {
                    Err(format!(
                        "an icon in `art` must be a wiki file name of 1 to {MAX_ICON_NAME_CHARS} characters."
                    ))
                } else {
                    Ok(ArtPiece::Icon(name))
                }
            }
            ArtPiece::Image(name) => clean_name(&name)
                .map(ArtPiece::Image)
                .map_err(|message| format!("image \"{name}\" in `art`: {message}")),
        })
        .collect()
}

/// Normalises a typed name for matching: trimmed, inner spaces collapsed, lower case.
fn key(name: &str) -> String {
    name.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

/// Finds an item by name, then by Adventurer's Log spelling.
fn find_item(catalog: &Catalog, name: &str) -> Result<Target, String> {
    let wanted = key(name);
    catalog
        .items
        .iter()
        .find(|item| key(&item.name) == wanted)
        .or_else(|| {
            catalog
                .items
                .iter()
                .find(|item| item.api_name.as_deref().map(key) == Some(wanted.clone()))
        })
        .map(|item| Target::Item {
            id: item.id,
            name: item.name.clone(),
        })
        .ok_or_else(|| {
            unknown(
                "item",
                name,
                catalog.items.iter().map(|item| item.name.as_str()),
            )
        })
}

/// Finds an item set by name.
fn find_set(catalog: &Catalog, name: &str) -> Result<Target, String> {
    let wanted = key(name);
    catalog
        .sets
        .iter()
        .find(|set| key(&set.name) == wanted)
        .map(|set| Target::Set {
            id: set.id,
            name: set.name.clone(),
            size: set.item_ids.len() as i64,
        })
        .ok_or_else(|| {
            unknown(
                "set",
                name,
                catalog.sets.iter().map(|set| set.name.as_str()),
            )
        })
}

/// The message for a name that matches nothing, suggesting the closest stored name if it is near.
fn unknown<'a>(kind: &str, name: &str, known: impl Iterator<Item = &'a str>) -> String {
    let wanted = key(name);
    let closest = known
        .map(|candidate| (edit_distance(&wanted, &key(candidate)), candidate))
        .min_by_key(|(distance, _)| *distance)
        .filter(|(distance, _)| *distance <= (wanted.chars().count() / 4).max(2));
    match closest {
        Some((_, suggestion)) => {
            format!("no {kind} is called \"{name}\". Did you mean \"{suggestion}\"?")
        }
        None => format!("no {kind} is called \"{name}\"."),
    }
}

/// The number of single-character insertions, deletions and substitutions between two strings.
fn edit_distance(a: &str, b: &str) -> usize {
    let b: Vec<char> = b.chars().collect();
    let mut previous: Vec<usize> = (0..=b.len()).collect();
    for (i, left) in a.chars().enumerate() {
        let mut current = vec![i + 1; b.len() + 1];
        for (j, right) in b.iter().enumerate() {
            let substitution = previous[j] + usize::from(left != *right);
            current[j + 1] = substitution.min(previous[j + 1] + 1).min(current[j] + 1);
        }
        previous = current;
    }
    previous[b.len()]
}

/// The reply listing what is wrong with a board file, cut to [`MAX_PROBLEMS_SHOWN`] lines.
pub fn problems_text(problems: &[String]) -> String {
    let mut text = format!(
        "Nothing was saved. Fix {} and try again:\n",
        if problems.len() == 1 {
            "this problem".to_string()
        } else {
            format!("these {} problems", problems.len())
        }
    );
    for problem in problems.iter().take(MAX_PROBLEMS_SHOWN) {
        text.push_str(&format!("\n• {problem}"));
    }
    if problems.len() > MAX_PROBLEMS_SHOWN {
        text.push_str(&format!(
            "\n…and {} more",
            problems.len() - MAX_PROBLEMS_SHOWN
        ));
    }
    text
}

/// Writes a board as JSON in the same format [`parse`] reads, leaving out default values.
pub fn export(tiles: &[Tile]) -> String {
    let file = BoardFile {
        version: Some(FORMAT_VERSION),
        tiles: tiles
            .iter()
            .map(|tile| {
                let (item, set) = match &tile.target {
                    Target::Item { name, .. } => (Some(name.clone()), None),
                    Target::Set { name, .. } => (None, Some(name.clone())),
                };
                TileSpec {
                    cell: cell_label(tile.row, tile.column),
                    item,
                    set,
                    count: (tile.required_count != 1).then_some(i64::from(tile.required_count)),
                    mode: (tile.count_mode == CountMode::Distinct).then_some(ModeSpec::Distinct),
                    label: tile.label.clone(),
                    detail: tile.detail.clone(),
                    art: tile
                        .art
                        .as_ref()
                        .map(|art| art.iter().map(ArtSpec::of).collect()),
                }
            })
            .collect(),
    };
    serde_json::to_string_pretty(&file).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::catalog::{CatalogItem, CatalogSet};

    fn catalog() -> Catalog {
        let item = |id: i64, name: &str, api_name: Option<&str>| CatalogItem {
            id,
            name: name.to_string(),
            api_name: api_name.map(str::to_string),
        };
        Catalog {
            items: vec![
                item(1, "Glacor core", None),
                item(2, "Devourer's Guard", Some("Devourer's armguard")),
                item(3, "Ancient scale", None),
            ],
            sets: vec![CatalogSet {
                id: 10,
                name: "GWD1 Hilts".to_string(),
                item_ids: vec![4, 5, 6, 7],
            }],
        }
    }

    fn planned(text: &str) -> Result<Vec<PlannedTile>, Vec<String>> {
        plan(&parse(text).unwrap(), 2, 3, 3, &catalog())
    }

    fn problems(text: &str) -> Vec<String> {
        planned(text).unwrap_err()
    }

    #[test]
    fn a_valid_board_resolves_every_tile_in_board_order() {
        let tiles = planned(
            r#"{"version": 1, "tiles": [
                {"cell": "R2 C3", "set": "gwd1 hilts", "count": 4, "mode": "distinct"},
                {"cell": "1,1", "item": " Glacor  core ", "label": "Frozen Core"},
                {"cell": "R1 C2", "item": "Ancient scale", "count": 100}
            ]}"#,
        )
        .unwrap();

        let cells: Vec<(i32, i32)> = tiles.iter().map(|t| (t.new.row, t.new.column)).collect();
        assert_eq!(cells, [(0, 0), (0, 1), (1, 2)]);
        assert_eq!(tiles[0].new.item_id, Some(1));
        assert_eq!(tiles[0].new.label.as_deref(), Some("Frozen Core"));
        assert_eq!(tiles[1].new.required_count, 100);
        assert_eq!(tiles[2].new.item_set_id, Some(10));
        assert_eq!(tiles[2].new.count_mode, CountMode::Distinct);
        assert!(tiles.iter().all(|tile| tile.new.bingo_id == 2));
    }

    #[test]
    fn defaults_are_one_drop_counted_in_total_with_no_label() {
        let tiles = planned(r#"{"tiles": [{"cell": "R1 C1", "set": "GWD1 Hilts"}]}"#).unwrap();

        assert_eq!(tiles[0].new.required_count, 1);
        assert_eq!(tiles[0].new.count_mode, CountMode::Total);
        assert_eq!(tiles[0].new.label, None);
    }

    #[test]
    fn an_item_matches_its_adventurers_log_spelling() {
        let tiles =
            planned(r#"{"tiles": [{"cell": "R1 C1", "item": "devourer's armguard"}]}"#).unwrap();

        assert_eq!(tiles[0].target.name(), "Devourer's Guard");
    }

    #[test]
    fn syntax_errors_and_unknown_fields_are_reported_with_their_position() {
        let broken = parse("{\"tiles\": [\n  {\"cell\": \"R1 C1\",}\n]}").unwrap_err();
        assert!(broken.contains("line 2"), "{broken}");

        let misspelt =
            parse(r#"{"tiles": [{"cell": "R1 C1", "item": "x", "cuont": 3}]}"#).unwrap_err();
        assert!(misspelt.contains("cuont"), "{misspelt}");

        let bad_mode =
            parse(r#"{"tiles": [{"cell": "R1 C1", "set": "x", "mode": "unique"}]}"#).unwrap_err();
        assert!(bad_mode.contains("unique"), "{bad_mode}");
    }

    #[test]
    fn every_problem_is_listed_with_its_tile() {
        let found = problems(
            r#"{"tiles": [
                {"cell": "R4 C1", "item": "Glacor core"},
                {"cell": "nowhere", "item": "Glacor core"},
                {"cell": "R1 C1", "item": "Glacor core", "set": "GWD1 Hilts"},
                {"cell": "R1 C2"},
                {"cell": "R1 C3", "item": "Glacor core", "mode": "distinct"},
                {"cell": "R2 C1", "set": "GWD1 Hilts", "count": 5, "mode": "distinct"},
                {"cell": "R2 C2", "item": "Glacor core", "count": 0},
                {"cell": "R2 C3", "item": "Glacor core", "label": "LONGLABEL"}
            ]}"#
            .replace("LONGLABEL", &"x".repeat(101))
            .as_str(),
        );

        assert_eq!(found.len(), 8, "{found:#?}");
        assert!(found[0].starts_with("Tile 1 (`R4 C1`): The board has 3 rows"));
        assert!(found[1].starts_with("Tile 2 (`nowhere`): `cell` must"));
        assert!(found[2].contains("not both"));
        assert!(found[3].contains("give an `item` or a `set`"));
        assert!(found[4].contains("only for sets"));
        assert!(found[5].contains("holds only 4"));
        assert!(found[6].contains("between 1 and"));
        assert!(found[7].contains("at most 100"));
    }

    #[test]
    fn a_cell_used_twice_names_the_first_tile() {
        let found = problems(
            r#"{"tiles": [
                {"cell": "R1 C1", "item": "Glacor core"},
                {"cell": "1 1", "item": "Ancient scale"}
            ]}"#,
        );

        assert_eq!(found, ["Tile 2 (`1 1`): R1 C1 is already used by tile 1."]);
    }

    #[test]
    fn an_unknown_name_suggests_a_near_one_only() {
        let found = problems(
            r#"{"tiles": [
                {"cell": "R1 C1", "item": "Glacor cor"},
                {"cell": "R1 C2", "set": "GWD Hilts"},
                {"cell": "R1 C3", "item": "Zuk cape"}
            ]}"#,
        );

        assert!(
            found[0].ends_with("Did you mean \"Glacor core\"?"),
            "{}",
            found[0]
        );
        assert!(
            found[1].ends_with("Did you mean \"GWD1 Hilts\"?"),
            "{}",
            found[1]
        );
        assert!(
            found[2].ends_with("no item is called \"Zuk cape\"."),
            "{}",
            found[2]
        );
    }

    #[test]
    fn an_empty_board_and_an_unknown_version_are_refused() {
        let found = problems(r#"{"version": 2, "tiles": []}"#);

        assert_eq!(found.len(), 2);
        assert!(found[0].contains("version"));
        assert!(found[1].contains("empty"));
    }

    #[test]
    fn the_problem_list_is_cut_with_a_count() {
        let many: Vec<String> = (1..=20).map(|n| format!("problem {n}")).collect();

        let text = problems_text(&many);

        assert!(text.starts_with("Nothing was saved. Fix these 20 problems"));
        assert!(text.contains("• problem 15"));
        assert!(!text.contains("• problem 16"));
        assert!(text.ends_with("…and 5 more"));
        assert!(problems_text(&many[..1]).contains("Fix this problem"));
    }

    #[test]
    fn an_exported_board_reads_back_as_the_same_tiles() {
        let original = planned(
            r#"{"tiles": [
                {"cell": "R1 C1", "item": "Glacor core", "label": "Frozen Core", "detail": "Hard mode"},
                {"cell": "R2 C3", "set": "GWD1 Hilts", "count": 4, "mode": "distinct",
                 "art": ["Bandos hilt", {"icon": "Zaros hilt"}, {"image": "Hilt banner"}]},
                {"cell": "R3 C2", "item": "Ancient scale", "count": 100}
            ]}"#,
        )
        .unwrap();
        let previews: Vec<Tile> = original.iter().map(PlannedTile::preview).collect();

        let text = export(&previews);
        let again = planned(&text).unwrap();

        assert_eq!(again, original);
        assert!(text.contains("\"version\": 1"));
        assert!(!text.contains("\"count\": 1,"));
        assert!(!text.contains("total"));
        assert!(text.contains("\"Zaros hilt\""));
        assert!(text.contains("\"image\": \"Hilt banner\""));
    }

    #[test]
    fn art_and_detail_are_checked() {
        let tiles = planned(
            r#"{"tiles": [{"cell": "R1 C1", "item": "Glacor core", "detail": "  Hard   mode ",
                "art": [" Glacor core ", {"image": "Frozen"}]}]}"#,
        )
        .unwrap();

        assert_eq!(tiles[0].new.detail.as_deref(), Some("Hard mode"));
        assert_eq!(
            tiles[0].new.art,
            Some(vec![
                ArtPiece::Icon("Glacor core".to_string()),
                ArtPiece::Image("Frozen".to_string())
            ])
        );
        let six = r#"{"tiles": [{"cell": "R1 C1", "item": "Glacor core", "art": ["a","b","c","d","e","f"]}]}"#;
        assert!(problems(six)[0].contains("1 to 5 pictures"));
        let bad =
            r#"{"tiles": [{"cell": "R1 C1", "item": "Glacor core", "art": [{"image": "a/b"}]}]}"#;
        assert!(problems(bad)[0].contains("image \"a/b\""));
    }

    #[test]
    fn edit_distance_counts_single_character_changes() {
        assert_eq!(edit_distance("kitten", "sitting"), 3);
        assert_eq!(edit_distance("", "abc"), 3);
        assert_eq!(edit_distance("same", "same"), 0);
    }
}
