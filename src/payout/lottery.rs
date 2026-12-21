use anyhow::{Context, Result};

use crate::payout::DrawUnit;
use crate::scoring::Board;
use crate::scoring::progress::TileProgress;
use crate::scoring::rulesets::Ruleset;

/// The bonus tickets a team earns for finishing every tile on the board.
pub const BLACKOUT_TICKETS: i64 = 5;

/// The lottery tickets a team has earned from its progress on every tile.
///
/// One ticket per completed tile, one more per completed row and per completed column, and
/// [`BLACKOUT_TICKETS`] for a blackout. These counts are fixed, whatever scoring rulesets the
/// bingo uses.
pub fn team_tickets(board: &Board, progress: &[TileProgress]) -> i64 {
    let done = progress.iter().filter(|tile| tile.is_done()).count() as i64;
    let earned = |ruleset: Ruleset| ruleset.bonus_awards(board, progress).len() as i64;
    done + earned(Ruleset::RowBonus { points: 1 })
        + earned(Ruleset::ColumnBonus { points: 1 })
        + earned(Ruleset::BlackoutBonus { points: 1 }) * BLACKOUT_TICKETS
}

/// A team's tickets, ready to enter the draw.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TeamTickets {
    pub team_id: i64,
    pub name: String,
    pub tickets: i64,
}

/// An active player on a team, who can be drawn when players are drawn one by one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TeamPlayer {
    pub team_id: i64,
    pub discord_id: i64,
}

/// One entry in the draw: a team id or a player's Discord id, and the tickets it holds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entrant {
    pub id: i64,
    pub tickets: i64,
}

/// Who enters the draw: each team with its tickets, or each active player holding their team's
/// tickets. Entries without tickets cannot win and are left out.
pub fn entrants(unit: DrawUnit, teams: &[TeamTickets], players: &[TeamPlayer]) -> Vec<Entrant> {
    let entered: Vec<Entrant> = match unit {
        DrawUnit::Team => teams
            .iter()
            .map(|team| Entrant {
                id: team.team_id,
                tickets: team.tickets,
            })
            .collect(),
        DrawUnit::Player => players
            .iter()
            .map(|player| Entrant {
                id: player.discord_id,
                tickets: teams
                    .iter()
                    .find(|team| team.team_id == player.team_id)
                    .map_or(0, |team| team.tickets),
            })
            .collect(),
    };
    entered
        .into_iter()
        .filter(|entrant| entrant.tickets > 0)
        .collect()
}

/// Draws up to `winners` different entrants, each draw weighted by tickets, and returns their
/// ids in the order drawn.
///
/// `uniform(n)` must return a uniformly random number below `n`. Once an entrant is drawn its
/// tickets leave the draw. With fewer entrants than winners, every entrant wins.
pub fn draw(entrants: &[Entrant], winners: i64, mut uniform: impl FnMut(u64) -> u64) -> Vec<i64> {
    let mut left: Vec<&Entrant> = entrants.iter().collect();
    let mut drawn = Vec::new();
    while (drawn.len() as i64) < winners && !left.is_empty() {
        let total: u64 = left.iter().map(|entrant| entrant.tickets as u64).sum();
        let mut ticket = uniform(total);
        let index = left
            .iter()
            .position(|entrant| {
                let held = entrant.tickets as u64;
                if ticket < held {
                    true
                } else {
                    ticket -= held;
                    false
                }
            })
            .unwrap_or(left.len() - 1);
        drawn.push(left.remove(index).id);
    }
    drawn
}

/// A uniformly random number below `bound`, from the operating system's secure generator.
///
/// Uses rejection sampling so no number is more likely than another.
///
/// # Errors
/// Returns an error if the operating system's generator fails.
pub fn secure_below(bound: u64) -> Result<u64> {
    anyhow::ensure!(bound > 0, "nothing to draw from");
    let zone = u64::MAX - (u64::MAX % bound);
    loop {
        let mut bytes = [0u8; 8];
        getrandom::fill(&mut bytes)
            .map_err(|error| anyhow::anyhow!("{error}"))
            .context("the secure random generator failed")?;
        let value = u64::from_le_bytes(bytes);
        if value < zone {
            return Ok(value % bound);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::count_mode::CountMode;
    use crate::db::tiles::{Target, Tile};
    use crate::scoring::BoardTile;
    use crate::test_support::at;

    fn board(rows: i32, columns: i32) -> Board {
        let tiles = (0..rows)
            .flat_map(|row| (0..columns).map(move |column| (row, column)))
            .map(|(row, column)| BoardTile {
                tile: Tile {
                    id: i64::from(row * columns + column),
                    row,
                    column,
                    target: Target::Item {
                        id: 1,
                        name: "x".to_string(),
                    },
                    count_mode: CountMode::Total,
                    required_count: 1,
                    label: None,
                    detail: None,
                    art: None,
                },
                items: Default::default(),
            })
            .collect();
        Board {
            rows,
            columns,
            tiles,
        }
    }

    fn progress(board: &Board, done: &[i64]) -> Vec<TileProgress> {
        board
            .tiles
            .iter()
            .map(|tile| TileProgress {
                tile_id: tile.tile.id,
                have: i32::from(done.contains(&tile.tile.id)),
                required: 1,
                completed_at: done
                    .contains(&tile.tile.id)
                    .then(|| at("2026-12-05T00:00:00Z")),
                drop_ids: Vec::new(),
                players: Vec::new(),
            })
            .collect()
    }

    #[test]
    fn tickets_count_tiles_lines_and_a_blackout() {
        let board = board(2, 2);

        assert_eq!(team_tickets(&board, &progress(&board, &[])), 0);
        assert_eq!(team_tickets(&board, &progress(&board, &[0])), 1);
        assert_eq!(team_tickets(&board, &progress(&board, &[0, 1])), 3);
        assert_eq!(team_tickets(&board, &progress(&board, &[0, 1, 2])), 5);
        assert_eq!(
            team_tickets(&board, &progress(&board, &[0, 1, 2, 3])),
            4 + 2 + 2 + 5
        );
    }

    fn teams() -> Vec<TeamTickets> {
        vec![
            TeamTickets {
                team_id: 1,
                name: "Red".to_string(),
                tickets: 3,
            },
            TeamTickets {
                team_id: 2,
                name: "Blue".to_string(),
                tickets: 0,
            },
            TeamTickets {
                team_id: 3,
                name: "Green".to_string(),
                tickets: 1,
            },
        ]
    }

    #[test]
    fn teams_enter_with_their_tickets_and_empty_ones_are_left_out() {
        assert_eq!(
            entrants(DrawUnit::Team, &teams(), &[]),
            [Entrant { id: 1, tickets: 3 }, Entrant { id: 3, tickets: 1 }]
        );
    }

    #[test]
    fn players_each_hold_their_teams_tickets() {
        let players = [
            TeamPlayer {
                team_id: 1,
                discord_id: 10,
            },
            TeamPlayer {
                team_id: 1,
                discord_id: 11,
            },
            TeamPlayer {
                team_id: 2,
                discord_id: 20,
            },
            TeamPlayer {
                team_id: 3,
                discord_id: 30,
            },
        ];

        assert_eq!(
            entrants(DrawUnit::Player, &teams(), &players),
            [
                Entrant { id: 10, tickets: 3 },
                Entrant { id: 11, tickets: 3 },
                Entrant { id: 30, tickets: 1 }
            ]
        );
    }

    #[test]
    fn a_draw_picks_by_ticket_and_never_twice() {
        let entered = [Entrant { id: 1, tickets: 3 }, Entrant { id: 3, tickets: 1 }];

        assert_eq!(draw(&entered, 1, |_| 0), [1]);
        assert_eq!(draw(&entered, 1, |_| 2), [1]);
        assert_eq!(draw(&entered, 1, |_| 3), [3]);
        assert_eq!(draw(&entered, 2, |_| 3), [3, 1]);
        assert_eq!(draw(&entered, 5, |_| 0), [1, 3]);
        assert!(draw(&[], 1, |_| 0).is_empty());
    }

    #[test]
    fn the_draw_asks_for_numbers_below_the_tickets_left() {
        let entered = [Entrant { id: 1, tickets: 3 }, Entrant { id: 3, tickets: 1 }];
        let mut asked = Vec::new();

        draw(&entered, 2, |bound| {
            asked.push(bound);
            0
        });

        assert_eq!(asked, [4, 1]);
    }

    #[test]
    fn secure_numbers_stay_below_the_bound() {
        for _ in 0..100 {
            assert!(secure_below(3).unwrap() < 3);
        }
        assert!(secure_below(0).is_err());
    }
}
