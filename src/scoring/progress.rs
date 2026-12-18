use std::collections::HashSet;

use chrono::{DateTime, Utc};

use crate::db::count_mode::CountMode;
use crate::db::tiles::Tile;
use crate::scoring::RecordedDrop;

/// How far one team has got on one tile.
///
/// `have` is the number of drops, or of different items for a `Distinct` tile, and may run past
/// `required`. `completed_at` is the time of the drop that first reached `required`.
/// `drop_ids` are the drops that counted, oldest first, and `players` are the people who got
/// them, each named once in the order they first contributed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TileProgress {
    pub tile_id: i64,
    pub have: i32,
    pub required: i32,
    pub completed_at: Option<DateTime<Utc>>,
    pub drop_ids: Vec<i64>,
    pub players: Vec<String>,
}

impl TileProgress {
    /// Whether the team has finished the tile.
    pub fn is_done(&self) -> bool {
        self.completed_at.is_some()
    }
}

/// Works out a team's progress on a tile from the drops that count toward it.
///
/// A `Total` tile counts every drop. A `Distinct` tile counts only the first drop of each item,
/// so repeats add nothing. Drops are taken oldest first, ties broken by id, so the completion
/// time does not depend on the order they were loaded in.
pub fn tile_progress(tile: &Tile, drops: &[&RecordedDrop]) -> TileProgress {
    let mut ordered: Vec<&RecordedDrop> = drops.to_vec();
    ordered.sort_by_key(|drop| (drop.occurred_at, drop.id));

    let mut seen_items = HashSet::new();
    let mut have = 0;
    let mut completed_at = None;
    let mut drop_ids = Vec::new();
    let mut players: Vec<String> = Vec::new();
    for drop in ordered {
        let counts = match tile.count_mode {
            CountMode::Total => true,
            CountMode::Distinct => seen_items.insert(drop.item_id),
        };
        if !counts {
            continue;
        }
        have += 1;
        drop_ids.push(drop.id);
        if !players.contains(&drop.player) {
            players.push(drop.player.clone());
        }
        if completed_at.is_none() && have >= tile.required_count {
            completed_at = Some(drop.occurred_at);
        }
    }

    TileProgress {
        tile_id: tile.id,
        have,
        required: tile.required_count,
        completed_at,
        drop_ids,
        players,
    }
}
