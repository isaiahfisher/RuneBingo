use std::collections::BTreeMap;

use anyhow::{Context, Result, bail};
use chrono::{DateTime, Utc};

use crate::scoring::progress::TileProgress;
use crate::scoring::{Award, AwardKind, Board};

/// The bonus points a ruleset gives when an admin does not choose an amount.
pub const DEFAULT_BONUS_POINTS: i64 = 1;

/// A scoring rule a bingo can switch on. Any number can be combined, at most one of each kind.
///
/// Rulesets change scoring at fixed steps. The bonuses add awards after tile progress is known.
/// `DropCountedOnlyOnce` changes which tiles a drop counts toward before progress is worked out,
/// and `PetsOnlyOnPetTiles` changes which items each tile counts, through [`crate::scoring::Board::exclude_pets`].
/// Each is stored as its [`RulesetKind`] plus a JSON object of settings, so a new ruleset with
/// different settings needs no new columns.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ruleset {
    RowBonus { points: i64 },
    ColumnBonus { points: i64 },
    BlackoutBonus { points: i64 },
    DropCountedOnlyOnce,
    PetsOnlyOnPetTiles,
}

/// Which ruleset, without its settings. This is what the `kind` column stores.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum RulesetKind {
    RowBonus,
    ColumnBonus,
    BlackoutBonus,
    DropCountedOnlyOnce,
    PetsOnlyOnPetTiles,
}

impl RulesetKind {
    /// The value stored in the `kind` column.
    pub fn as_str(self) -> &'static str {
        match self {
            RulesetKind::RowBonus => "row_bonus",
            RulesetKind::ColumnBonus => "column_bonus",
            RulesetKind::BlackoutBonus => "blackout_bonus",
            RulesetKind::DropCountedOnlyOnce => "drop_counted_only_once",
            RulesetKind::PetsOnlyOnPetTiles => "pets_only_on_pet_tiles",
        }
    }

    /// Reads a stored `kind`, or `None` if it is not a known ruleset.
    pub fn from_db(value: &str) -> Option<Self> {
        [
            RulesetKind::RowBonus,
            RulesetKind::ColumnBonus,
            RulesetKind::BlackoutBonus,
            RulesetKind::DropCountedOnlyOnce,
            RulesetKind::PetsOnlyOnPetTiles,
        ]
        .into_iter()
        .find(|kind| kind.as_str() == value)
    }

    /// The ruleset's name as players read it.
    pub fn title(self) -> &'static str {
        match self {
            RulesetKind::RowBonus => "Row bonus",
            RulesetKind::ColumnBonus => "Column bonus",
            RulesetKind::BlackoutBonus => "Blackout bonus",
            RulesetKind::DropCountedOnlyOnce => "Drop counted only once",
            RulesetKind::PetsOnlyOnPetTiles => "Pets only on pet tiles",
        }
    }

    /// Whether the ruleset takes a number of bonus points.
    pub fn has_points(self) -> bool {
        !matches!(
            self,
            RulesetKind::DropCountedOnlyOnce | RulesetKind::PetsOnlyOnPetTiles
        )
    }

    /// Builds the ruleset from its kind and, for a bonus, the points to give.
    pub fn with_points(self, points: i64) -> Ruleset {
        match self {
            RulesetKind::RowBonus => Ruleset::RowBonus { points },
            RulesetKind::ColumnBonus => Ruleset::ColumnBonus { points },
            RulesetKind::BlackoutBonus => Ruleset::BlackoutBonus { points },
            RulesetKind::DropCountedOnlyOnce => Ruleset::DropCountedOnlyOnce,
            RulesetKind::PetsOnlyOnPetTiles => Ruleset::PetsOnlyOnPetTiles,
        }
    }
}

impl Ruleset {
    /// Which ruleset this is.
    pub fn kind(self) -> RulesetKind {
        match self {
            Ruleset::RowBonus { .. } => RulesetKind::RowBonus,
            Ruleset::ColumnBonus { .. } => RulesetKind::ColumnBonus,
            Ruleset::BlackoutBonus { .. } => RulesetKind::BlackoutBonus,
            Ruleset::DropCountedOnlyOnce => RulesetKind::DropCountedOnlyOnce,
            Ruleset::PetsOnlyOnPetTiles => RulesetKind::PetsOnlyOnPetTiles,
        }
    }

    /// The bonus points, for the rulesets that give them.
    pub fn points(self) -> Option<i64> {
        match self {
            Ruleset::RowBonus { points }
            | Ruleset::ColumnBonus { points }
            | Ruleset::BlackoutBonus { points } => Some(points),
            Ruleset::DropCountedOnlyOnce | Ruleset::PetsOnlyOnPetTiles => None,
        }
    }

    /// The JSON object stored in the `settings` column.
    pub fn settings_json(self) -> String {
        match self.points() {
            Some(points) => serde_json::json!({ "points": points }).to_string(),
            None => "{}".to_string(),
        }
    }

    /// Reads a stored ruleset from its `kind` and `settings`.
    ///
    /// # Errors
    /// Returns an error if the kind is unknown or a bonus has no whole number of points.
    pub fn from_stored(kind: &str, settings: &str) -> Result<Self> {
        let kind =
            RulesetKind::from_db(kind).with_context(|| format!("unknown ruleset {kind:?}"))?;
        if !kind.has_points() {
            return Ok(kind.with_points(0));
        }
        let settings: serde_json::Value = serde_json::from_str(settings)
            .with_context(|| format!("the {} settings are not JSON", kind.as_str()))?;
        let Some(points) = settings.get("points").and_then(serde_json::Value::as_i64) else {
            bail!(
                "the {} settings have no whole number of points",
                kind.as_str()
            );
        };
        Ok(kind.with_points(points))
    }

    /// What the ruleset does, in one line for players.
    pub fn describe(self) -> String {
        let points = |points: i64| {
            let noun = if points == 1 { "point" } else { "points" };
            format!("{points} bonus {noun}")
        };
        match self {
            Ruleset::RowBonus { points: bonus } => {
                format!("{} for each row whose tiles are all done", points(bonus))
            }
            Ruleset::ColumnBonus { points: bonus } => {
                format!("{} for each column whose tiles are all done", points(bonus))
            }
            Ruleset::BlackoutBonus { points: bonus } => {
                format!("{} for finishing every tile on the board", points(bonus))
            }
            Ruleset::DropCountedOnlyOnce => {
                "A drop that fits several tiles counts for one, chosen with /drop claim".to_string()
            }
            Ruleset::PetsOnlyOnPetTiles => {
                "A boss pet counts only toward a tile asking for that pet or for a set of pets, not toward its boss's drop set"
                    .to_string()
            }
        }
    }

    /// The bonus awards this ruleset gives a team, from its progress on every tile.
    ///
    /// `progress` lines up with `board.tiles`. A row or column earns its bonus once it has at least
    /// one tile and all of its tiles are done, so empty cells do not block it. The blackout bonus
    /// needs every placed tile done. Each award is earned when the last of its tiles was done.
    pub fn bonus_awards(self, board: &Board, progress: &[TileProgress]) -> Vec<Award> {
        match self {
            Ruleset::RowBonus { points } => line_awards(board, progress, points, |tile| {
                (tile.row, AwardKind::Row { row: tile.row })
            }),
            Ruleset::ColumnBonus { points } => line_awards(board, progress, points, |tile| {
                (
                    tile.column,
                    AwardKind::Column {
                        column: tile.column,
                    },
                )
            }),
            Ruleset::BlackoutBonus { points } => all_done_at(progress.iter())
                .filter(|_| !progress.is_empty())
                .map(|earned_at| Award {
                    kind: AwardKind::Blackout,
                    points,
                    earned_at,
                })
                .into_iter()
                .collect(),
            Ruleset::DropCountedOnlyOnce | Ruleset::PetsOnlyOnPetTiles => Vec::new(),
        }
    }
}

/// When every tile in a group was done, the latest completion time, or `None` if any is open.
fn all_done_at<'a>(progress: impl Iterator<Item = &'a TileProgress>) -> Option<DateTime<Utc>> {
    let mut latest = None;
    for tile in progress {
        let done = tile.completed_at?;
        latest = Some(latest.map_or(done, |current: DateTime<Utc>| current.max(done)));
    }
    latest
}

/// One award per row or column, chosen by `line_of`, whose tiles are all done.
fn line_awards(
    board: &Board,
    progress: &[TileProgress],
    points: i64,
    line_of: impl Fn(&crate::db::tiles::Tile) -> (i32, AwardKind),
) -> Vec<Award> {
    let mut lines: BTreeMap<i32, (AwardKind, Vec<&TileProgress>)> = BTreeMap::new();
    for (tile, tile_progress) in board.tiles.iter().zip(progress) {
        let (line, kind) = line_of(&tile.tile);
        lines
            .entry(line)
            .or_insert_with(|| (kind, Vec::new()))
            .1
            .push(tile_progress);
    }
    lines
        .into_values()
        .filter_map(|(kind, tiles)| {
            Some(Award {
                kind,
                points,
                earned_at: all_done_at(tiles.into_iter())?,
            })
        })
        .collect()
}
