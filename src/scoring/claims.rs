use std::collections::HashMap;

use chrono::Duration;

use crate::db::count_mode::CountMode;
use crate::scoring::progress::TileProgress;
use crate::scoring::{RecordedDrop, ScoringInput, assign_drops, team_progress};

/// How long after a bingo ends its banked drops are claimed automatically if the poller has not
/// already done so after the last poll. Manual claims are refused from then on.
pub const FINALIZE_AFTER_END: Duration = Duration::minutes(20);

/// A claim the bot makes by itself: the drop and the tile it now counts for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct AutoClaim {
    pub drop_id: i64,
    pub tile_id: i64,
}

/// Whether a drop would move a team forward on a tile: the tile is not done yet and, for a tile
/// counting different items, the team does not have this item on it already.
fn adds_progress(
    progress: &TileProgress,
    mode: CountMode,
    drop: &RecordedDrop,
    item_of: &HashMap<i64, i64>,
) -> bool {
    if progress.is_done() {
        return false;
    }
    match mode {
        CountMode::Total => true,
        CountMode::Distinct => !progress
            .drop_ids
            .iter()
            .any(|counted| item_of.get(counted) == Some(&drop.item_id)),
    }
}

/// Picks a tile for a banked drop at the end of a bingo, from the tiles it fits.
///
/// A tile the drop would finish comes first, then the unfinished tile it moves forward that is
/// closest to done, then the first tile it fits. Ties go to board order.
fn final_choice(useful: &[(i64, &TileProgress)], fits: &[i64]) -> Option<i64> {
    useful
        .iter()
        .find(|(_, progress)| progress.have + 1 >= progress.required)
        .or_else(|| {
            useful
                .iter()
                .min_by_key(|(_, progress)| progress.required - progress.have)
        })
        .map(|(tile, _)| *tile)
        .or_else(|| fits.first().copied())
}

/// The claims to make automatically for drops banked under
/// [`crate::scoring::rulesets::Ruleset::DropCountedOnlyOnce`].
///
/// A banked drop that would move its team forward on exactly one of the tiles it fits is claimed
/// for that tile. Drops are settled oldest first and progress is worked out again after every
/// claim, so one claim can make another drop's choice clear. With `finalize`, used once the bingo
/// is over, every drop still banked is claimed too, preferring a tile it would finish. Claims
/// already made are never changed. Without the ruleset nothing is claimed.
pub fn settle(input: &ScoringInput, finalize: bool) -> Vec<AutoClaim> {
    if !input.counts_drops_once() {
        return Vec::new();
    }
    let item_of: HashMap<i64, i64> = input
        .drops
        .iter()
        .map(|drop| (drop.id, drop.item_id))
        .collect();
    let mut working = input.clone();
    let mut made = Vec::new();

    loop {
        let assignment = assign_drops(&working);
        let mut banked: Vec<&RecordedDrop> = working
            .drops
            .iter()
            .filter(|drop| assignment.banked.contains(&drop.id))
            .collect();
        banked.sort_by_key(|drop| (drop.occurred_at, drop.id));

        let mut decided = None;
        let mut fallback = None;
        for drop in banked {
            let Some(team_id) = drop.team_id else {
                continue;
            };
            let progress = team_progress(&working, team_id, &assignment.drop_tiles);
            let fits = working.board.tiles_for(drop.item_id);
            let useful: Vec<(i64, &TileProgress)> = working
                .board
                .tiles
                .iter()
                .zip(&progress)
                .filter(|(tile, tile_progress)| {
                    fits.contains(&tile.tile.id)
                        && adds_progress(tile_progress, tile.tile.count_mode, drop, &item_of)
                })
                .map(|(tile, tile_progress)| (tile.tile.id, tile_progress))
                .collect();
            if let [(tile_id, _)] = useful.as_slice() {
                decided = Some((drop.id, *tile_id));
                break;
            }
            if finalize && fallback.is_none() {
                fallback = final_choice(&useful, &fits).map(|tile| (drop.id, tile));
            }
        }

        let Some((drop_id, tile_id)) = decided.or(fallback) else {
            return made;
        };
        working.claims.insert(drop_id, tile_id);
        made.push(AutoClaim { drop_id, tile_id });
    }
}
