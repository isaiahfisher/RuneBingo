pub mod claims;
pub mod progress;
pub mod rulesets;

use std::collections::{HashMap, HashSet};

use chrono::{DateTime, Utc};

use crate::db::count_mode::CountMode;
use crate::db::tiles::{Target, Tile};
use crate::scoring::progress::{TileProgress, tile_progress};
use crate::scoring::rulesets::Ruleset;

/// A placed tile together with every item id that counts toward it: the tile's item, or each
/// item of its set.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BoardTile {
    pub tile: Tile,
    pub items: HashSet<i64>,
}

/// A bingo's board: its size and its placed tiles in board order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Board {
    pub rows: i32,
    pub columns: i32,
    pub tiles: Vec<BoardTile>,
}

impl Board {
    /// The tiles a drop of `item_id` fits, in board order.
    pub fn tiles_for(&self, item_id: i64) -> Vec<i64> {
        self.tiles
            .iter()
            .filter(|tile| tile.items.contains(&item_id))
            .map(|tile| tile.tile.id)
            .collect()
    }

    /// Takes boss pets out of the items set tiles count, for [Ruleset::PetsOnlyOnPetTiles].
    ///
    /// A tile asking for one item keeps it, pet or not, and so does a set tile whose items are all
    /// pets, such as the Boss pets set. Every other set tile loses its pets, and its set size
    /// shrinks to match. A different-items tile that would then ask for more items than its set
    /// still holds asks for all of them instead, so a full-set tile stays possible.
    pub fn exclude_pets(&mut self, pets: &HashSet<i64>) {
        for board_tile in &mut self.tiles {
            if !board_tile.tile.target.is_set() || board_tile.items.is_subset(pets) {
                continue;
            }
            board_tile.items.retain(|item| !pets.contains(item));
            let left = board_tile.items.len() as i64;
            if let Target::Set { size, .. } = &mut board_tile.tile.target {
                *size = left;
            }
            if board_tile.tile.count_mode == CountMode::Distinct {
                let left = i32::try_from(left).unwrap_or(i32::MAX);
                board_tile.tile.required_count = board_tile.tile.required_count.min(left);
            }
        }
    }
}

/// A team that can score.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TeamInfo {
    pub id: i64,
    pub name: String,
}

/// A recorded drop, with who got it and which team they are on now.
///
/// `team_id` is the player's current team, so a player moved between teams takes their drops with
/// them. A player on no team scores for nobody. `added_by` is the admin who added the drop by
/// hand, or `None` when the poller found it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecordedDrop {
    pub id: i64,
    pub participant_id: i64,
    pub player: String,
    pub team_id: Option<i64>,
    pub item_id: i64,
    pub item_name: String,
    pub occurred_at: DateTime<Utc>,
    pub added_by: Option<i64>,
}

/// Everything scoring needs about one bingo, loaded in one go.
///
/// `claims` maps a drop id to the tile it was claimed for. Claims only matter while
/// [`Ruleset::DropCountedOnlyOnce`] is on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScoringInput {
    pub board: Board,
    pub teams: Vec<TeamInfo>,
    pub drops: Vec<RecordedDrop>,
    pub rulesets: Vec<Ruleset>,
    pub claims: HashMap<i64, i64>,
}

impl ScoringInput {
    /// Whether a drop that fits several tiles counts for only one of them.
    pub fn counts_drops_once(&self) -> bool {
        self.rulesets.contains(&Ruleset::DropCountedOnlyOnce)
    }
}

/// What earned a team points.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AwardKind {
    Tile { tile_id: i64 },
    Row { row: i32 },
    Column { column: i32 },
    Blackout,
}

/// Points a team earned, and when it earned them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Award {
    pub kind: AwardKind,
    pub points: i64,
    pub earned_at: DateTime<Utc>,
}

/// One team's result: progress on every tile in board order, the awards earned, and its rank.
///
/// `reached_at` is when the team reached its current score, the time of its latest award, and
/// breaks ties between teams with the same points. It is `None` while the team has no points.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TeamStanding {
    pub team: TeamInfo,
    pub rank: usize,
    pub points: i64,
    pub tiles_done: usize,
    pub reached_at: Option<DateTime<Utc>>,
    pub progress: Vec<TileProgress>,
    pub awards: Vec<Award>,
}

/// Which tiles each drop counts toward, and which drops are banked waiting for a claim.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Assignment {
    pub drop_tiles: HashMap<i64, Vec<i64>>,
    pub banked: Vec<i64>,
}

/// The scored bingo: teams in rank order, which tiles each drop counted toward, and the drops
/// still banked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Standings {
    pub teams: Vec<TeamStanding>,
    pub drop_tiles: HashMap<i64, Vec<i64>>,
    pub banked: Vec<i64>,
}

impl Standings {
    /// The standing of one team, if it exists.
    pub fn team(&self, team_id: i64) -> Option<&TeamStanding> {
        self.teams
            .iter()
            .find(|standing| standing.team.id == team_id)
    }
}

/// Decides which tiles each drop counts toward.
///
/// Normally a drop counts for every tile it fits. With [`Ruleset::DropCountedOnlyOnce`], a drop
/// that fits one tile counts there, and a drop that fits several counts only for the tile it was
/// claimed for. Without a usable claim it is banked and counts for nothing yet. A claim for a
/// tile the drop no longer fits, after the tile was changed, is ignored. Drops from players on no
/// team, and drops that fit no tile, are left out.
pub fn assign_drops(input: &ScoringInput) -> Assignment {
    let once = input.counts_drops_once();
    let mut assignment = Assignment::default();
    for drop in input.drops.iter().filter(|drop| drop.team_id.is_some()) {
        let fits = input.board.tiles_for(drop.item_id);
        let counted = match fits.len() {
            0 => continue,
            1 => fits,
            _ if !once => fits,
            _ => match input
                .claims
                .get(&drop.id)
                .filter(|tile| fits.contains(tile))
            {
                Some(tile) => vec![*tile],
                None => {
                    assignment.banked.push(drop.id);
                    continue;
                }
            },
        };
        assignment.drop_tiles.insert(drop.id, counted);
    }
    assignment
}

/// Each team's progress on every tile, in board order, from the drops assigned to tiles.
pub fn team_progress(
    input: &ScoringInput,
    team_id: i64,
    drop_tiles: &HashMap<i64, Vec<i64>>,
) -> Vec<TileProgress> {
    let team_drops: Vec<&RecordedDrop> = input
        .drops
        .iter()
        .filter(|drop| drop.team_id == Some(team_id))
        .collect();
    input
        .board
        .tiles
        .iter()
        .map(|tile| {
            let counted: Vec<&RecordedDrop> = team_drops
                .iter()
                .copied()
                .filter(|drop| {
                    drop_tiles
                        .get(&drop.id)
                        .is_some_and(|tiles| tiles.contains(&tile.tile.id))
                })
                .collect();
            tile_progress(&tile.tile, &counted)
        })
        .collect()
}

/// The awards a team earned: one point for each completed tile, then each ruleset's bonuses.
///
/// The tile's own stored points are not used.
pub fn awards(board: &Board, progress: &[TileProgress], rulesets: &[Ruleset]) -> Vec<Award> {
    let mut awards: Vec<Award> = progress
        .iter()
        .filter_map(|tile| {
            Some(Award {
                kind: AwardKind::Tile {
                    tile_id: tile.tile_id,
                },
                points: 1,
                earned_at: tile.completed_at?,
            })
        })
        .collect();
    for ruleset in rulesets {
        awards.extend(ruleset.bonus_awards(board, progress));
    }
    awards
}

/// Scores a bingo: assigns drops to tiles, works out each team's progress and awards, and ranks
/// the teams.
///
/// Teams are ranked by points, most first, then by who reached their score first. Teams still
/// level after that share a rank, and are listed by name.
pub fn score(input: &ScoringInput) -> Standings {
    let assignment = assign_drops(input);
    let mut teams: Vec<TeamStanding> = input
        .teams
        .iter()
        .map(|team| {
            let progress = team_progress(input, team.id, &assignment.drop_tiles);
            let awards = awards(&input.board, &progress, &input.rulesets);
            TeamStanding {
                team: team.clone(),
                rank: 0,
                points: awards.iter().map(|award| award.points).sum(),
                tiles_done: progress.iter().filter(|tile| tile.is_done()).count(),
                reached_at: awards.iter().map(|award| award.earned_at).max(),
                progress,
                awards,
            }
        })
        .collect();

    teams.sort_by(|a, b| {
        b.points
            .cmp(&a.points)
            .then_with(|| compare_reached(a.reached_at, b.reached_at))
            .then_with(|| a.team.name.to_lowercase().cmp(&b.team.name.to_lowercase()))
    });
    for index in 0..teams.len() {
        teams[index].rank = match index.checked_sub(1).map(|previous| &teams[previous]) {
            Some(previous)
                if previous.points == teams[index].points
                    && previous.reached_at == teams[index].reached_at =>
            {
                previous.rank
            }
            _ => index + 1,
        };
    }

    Standings {
        teams,
        drop_tiles: assignment.drop_tiles,
        banked: assignment.banked,
    }
}

/// Orders reach times earliest first, with a team that has not scored last.
fn compare_reached(a: Option<DateTime<Utc>>, b: Option<DateTime<Utc>>) -> std::cmp::Ordering {
    match (a, b) {
        (Some(a), Some(b)) => a.cmp(&b),
        (Some(_), None) => std::cmp::Ordering::Less,
        (None, Some(_)) => std::cmp::Ordering::Greater,
        (None, None) => std::cmp::Ordering::Equal,
    }
}

#[cfg(test)]
mod tests;
