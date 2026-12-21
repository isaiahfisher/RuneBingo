use super::*;
use crate::db::count_mode::CountMode;
use crate::db::tiles::Target;
use crate::scoring::rulesets::Ruleset;

pub(crate) fn at(timestamp: &str) -> DateTime<Utc> {
    timestamp.parse().unwrap()
}

/// A tile at `(row, column)` that `items` count toward.
pub(crate) fn tile(
    id: i64,
    (row, column): (i32, i32),
    items: &[i64],
    mode: CountMode,
    required: i32,
) -> BoardTile {
    BoardTile {
        tile: Tile {
            id,
            row,
            column,
            target: Target::Item {
                id: items[0],
                name: format!("item {}", items[0]),
            },
            count_mode: mode,
            required_count: required,
            label: None,
            detail: None,
            art: None,
        },
        items: items.iter().copied().collect(),
    }
}

pub(crate) fn drop_of(
    id: i64,
    player: &str,
    team: Option<i64>,
    item: i64,
    when: &str,
) -> RecordedDrop {
    RecordedDrop {
        id,
        participant_id: id * 10,
        player: player.to_string(),
        team_id: team,
        item_id: item,
        item_name: format!("item {item}"),
        occurred_at: at(when),
        added_by: None,
    }
}

pub(crate) fn team(id: i64, name: &str) -> TeamInfo {
    TeamInfo {
        id,
        name: name.to_string(),
    }
}

fn input(tiles: Vec<BoardTile>, teams: Vec<TeamInfo>, drops: Vec<RecordedDrop>) -> ScoringInput {
    ScoringInput {
        board: Board {
            rows: 3,
            columns: 3,
            tiles,
        },
        teams,
        drops,
        rulesets: Vec::new(),
        claims: HashMap::new(),
    }
}

fn with_rules(mut scoring: ScoringInput, rulesets: &[Ruleset]) -> ScoringInput {
    scoring.rulesets = rulesets.to_vec();
    scoring
}

fn points_of(scored: &Standings, team_id: i64) -> i64 {
    scored.team(team_id).unwrap().points
}

/// A full 2x2 board of single-item tiles, items 100 to 103 in board order.
fn square() -> Vec<BoardTile> {
    vec![
        tile(1, (0, 0), &[100], CountMode::Total, 1),
        tile(2, (0, 1), &[101], CountMode::Total, 1),
        tile(3, (1, 0), &[102], CountMode::Total, 1),
        tile(4, (1, 1), &[103], CountMode::Total, 1),
    ]
}

#[test]
fn a_row_bonus_is_earned_when_the_rows_last_tile_is_done() {
    let scoring = with_rules(
        input(
            square(),
            vec![team(1, "Red")],
            vec![
                drop_of(1, "A", Some(1), 100, "2026-12-18T10:00:00Z"),
                drop_of(2, "A", Some(1), 101, "2026-12-18T12:00:00Z"),
                drop_of(3, "A", Some(1), 102, "2026-12-18T13:00:00Z"),
            ],
        ),
        &[Ruleset::RowBonus { points: 5 }],
    );

    let scored = score(&scoring);

    let red = scored.team(1).unwrap();
    assert_eq!(red.points, 3 + 5);
    assert!(red.awards.contains(&Award {
        kind: AwardKind::Row { row: 0 },
        points: 5,
        earned_at: at("2026-12-18T12:00:00Z"),
    }));
    assert_eq!(red.reached_at, Some(at("2026-12-18T13:00:00Z")));
}

#[test]
fn column_and_blackout_bonuses_stack_with_rows() {
    let drops = (0..4)
        .map(|index| drop_of(index + 1, "A", Some(1), 100 + index, "2026-12-18T10:00:00Z"))
        .collect();
    let scoring = with_rules(
        input(square(), vec![team(1, "Red")], drops),
        &[
            Ruleset::RowBonus { points: 1 },
            Ruleset::ColumnBonus { points: 2 },
            Ruleset::BlackoutBonus { points: 10 },
        ],
    );

    let scored = score(&scoring);

    let rows = 2;
    let columns = 2 * 2;
    assert_eq!(points_of(&scored, 1), 4 + rows + columns + 10);
}

#[test]
fn an_empty_cell_does_not_block_a_line_bonus_but_an_open_tile_does() {
    let tiles = vec![
        tile(1, (0, 0), &[100], CountMode::Total, 1),
        tile(2, (1, 0), &[101], CountMode::Total, 1),
        tile(3, (1, 1), &[102], CountMode::Total, 1),
    ];
    let scoring = with_rules(
        input(
            tiles,
            vec![team(1, "Red")],
            vec![
                drop_of(1, "A", Some(1), 100, "2026-12-18T10:00:00Z"),
                drop_of(2, "A", Some(1), 101, "2026-12-18T11:00:00Z"),
            ],
        ),
        &[
            Ruleset::RowBonus { points: 1 },
            Ruleset::BlackoutBonus { points: 10 },
        ],
    );

    let red = score(&scoring).teams.remove(0);

    let bonus_kinds: Vec<AwardKind> = red
        .awards
        .iter()
        .map(|award| award.kind)
        .filter(|kind| !matches!(kind, AwardKind::Tile { .. }))
        .collect();
    assert_eq!(bonus_kinds, [AwardKind::Row { row: 0 }]);
}

#[test]
fn a_board_with_no_tiles_earns_no_blackout() {
    let scoring = with_rules(
        input(Vec::new(), vec![team(1, "Red")], Vec::new()),
        &[Ruleset::BlackoutBonus { points: 10 }],
    );

    assert_eq!(points_of(&score(&scoring), 1), 0);
}

/// Two tiles that both take item 100: a single-item tile and a set tile.
fn overlapping() -> Vec<BoardTile> {
    vec![
        tile(1, (0, 0), &[100], CountMode::Total, 1),
        tile(2, (0, 1), &[100, 101], CountMode::Distinct, 2),
    ]
}

#[test]
fn with_drops_counted_once_a_drop_fitting_two_tiles_is_banked_until_claimed() {
    let mut scoring = with_rules(
        input(
            overlapping(),
            vec![team(1, "Red")],
            vec![
                drop_of(1, "A", Some(1), 100, "2026-12-18T10:00:00Z"),
                drop_of(2, "A", Some(1), 101, "2026-12-18T11:00:00Z"),
            ],
        ),
        &[Ruleset::DropCountedOnlyOnce],
    );

    let banked = score(&scoring);
    assert_eq!(banked.banked, [1]);
    assert_eq!(banked.drop_tiles[&2], [2]);
    assert_eq!(points_of(&banked, 1), 0);

    scoring.claims.insert(1, 2);
    let claimed = score(&scoring);
    assert!(claimed.banked.is_empty());
    assert_eq!(claimed.drop_tiles[&1], [2]);
    assert_eq!(points_of(&claimed, 1), 1);
}

#[test]
fn a_claim_for_a_tile_the_drop_no_longer_fits_is_ignored() {
    let mut scoring = with_rules(
        input(
            overlapping(),
            vec![team(1, "Red")],
            vec![drop_of(1, "A", Some(1), 100, "2026-12-18T10:00:00Z")],
        ),
        &[Ruleset::DropCountedOnlyOnce],
    );
    scoring.claims.insert(1, 99);

    assert_eq!(score(&scoring).banked, [1]);
}

#[test]
fn claims_are_ignored_without_the_ruleset() {
    let mut scoring = input(
        overlapping(),
        vec![team(1, "Red")],
        vec![drop_of(1, "A", Some(1), 100, "2026-12-18T10:00:00Z")],
    );
    scoring.claims.insert(1, 2);

    assert_eq!(score(&scoring).drop_tiles[&1], [1, 2]);
}

#[test]
fn a_banked_drop_useful_for_only_one_tile_is_claimed_for_it() {
    let scoring = with_rules(
        input(
            overlapping(),
            vec![team(1, "Red")],
            vec![
                drop_of(1, "A", Some(1), 100, "2026-12-18T10:00:00Z"),
                drop_of(2, "B", Some(1), 100, "2026-12-18T11:00:00Z"),
            ],
        ),
        &[Ruleset::DropCountedOnlyOnce],
    );

    assert!(claims::settle(&scoring, false).is_empty());

    let mut one_done = scoring.clone();
    one_done.claims.insert(1, 1);
    assert_eq!(
        claims::settle(&one_done, false),
        [claims::AutoClaim {
            drop_id: 2,
            tile_id: 2
        }]
    );
}

#[test]
fn a_repeat_item_is_not_useful_to_a_distinct_tile_that_already_has_it() {
    let mut scoring = with_rules(
        input(
            overlapping(),
            vec![team(1, "Red")],
            vec![
                drop_of(1, "A", Some(1), 100, "2026-12-18T10:00:00Z"),
                drop_of(2, "B", Some(1), 100, "2026-12-18T11:00:00Z"),
            ],
        ),
        &[Ruleset::DropCountedOnlyOnce],
    );
    scoring.claims.insert(1, 2);

    assert_eq!(
        claims::settle(&scoring, false),
        [claims::AutoClaim {
            drop_id: 2,
            tile_id: 1
        }]
    );
}

#[test]
fn finalizing_claims_every_banked_drop_preferring_a_tile_it_finishes() {
    let tiles = vec![
        tile(1, (0, 0), &[100, 101, 102], CountMode::Total, 3),
        tile(2, (0, 1), &[100, 103], CountMode::Total, 2),
    ];
    let scoring = with_rules(
        input(
            tiles,
            vec![team(1, "Red")],
            vec![
                drop_of(1, "A", Some(1), 103, "2026-12-18T09:00:00Z"),
                drop_of(2, "A", Some(1), 100, "2026-12-18T10:00:00Z"),
            ],
        ),
        &[Ruleset::DropCountedOnlyOnce],
    );

    assert!(claims::settle(&scoring, false).is_empty());
    let made = claims::settle(&scoring, true);

    assert_eq!(
        made,
        [claims::AutoClaim {
            drop_id: 2,
            tile_id: 2
        }]
    );
}

#[test]
fn finalizing_without_a_finish_picks_the_tile_closest_to_done() {
    let tiles = vec![
        tile(1, (0, 0), &[100, 101], CountMode::Total, 5),
        tile(2, (0, 1), &[100, 102], CountMode::Total, 3),
    ];
    let scoring = with_rules(
        input(
            tiles,
            vec![team(1, "Red")],
            vec![drop_of(1, "A", Some(1), 100, "2026-12-18T10:00:00Z")],
        ),
        &[Ruleset::DropCountedOnlyOnce],
    );

    assert_eq!(
        claims::settle(&scoring, true),
        [claims::AutoClaim {
            drop_id: 1,
            tile_id: 2
        }]
    );
}

#[test]
fn settling_does_nothing_without_the_ruleset() {
    let scoring = input(
        overlapping(),
        vec![team(1, "Red")],
        vec![drop_of(1, "A", Some(1), 100, "2026-12-18T10:00:00Z")],
    );

    assert!(claims::settle(&scoring, true).is_empty());
}

#[test]
fn stored_rulesets_round_trip_through_their_settings() {
    for ruleset in [
        Ruleset::RowBonus { points: 3 },
        Ruleset::ColumnBonus { points: 1 },
        Ruleset::BlackoutBonus { points: 25 },
        Ruleset::DropCountedOnlyOnce,
    ] {
        let stored = Ruleset::from_stored(ruleset.kind().as_str(), &ruleset.settings_json());
        assert_eq!(stored.unwrap(), ruleset);
    }
    assert!(Ruleset::from_stored("row_bonus", "{}").is_err());
    assert!(Ruleset::from_stored("diagonal_bonus", "{}").is_err());
}

#[test]
fn a_single_item_tile_is_done_by_the_drop_that_reaches_the_count() {
    let board = [tile(1, (0, 0), &[100], CountMode::Total, 2)];
    let drops = [
        drop_of(2, "B", Some(1), 100, "2026-12-18T12:00:00Z"),
        drop_of(1, "A", Some(1), 100, "2026-12-18T10:00:00Z"),
        drop_of(3, "A", Some(1), 100, "2026-12-18T14:00:00Z"),
    ];
    let refs: Vec<&RecordedDrop> = drops.iter().collect();

    let progress = tile_progress(&board[0].tile, &refs);

    assert_eq!(progress.have, 3);
    assert_eq!(progress.completed_at, Some(at("2026-12-18T12:00:00Z")));
    assert_eq!(progress.drop_ids, [1, 2, 3]);
    assert_eq!(progress.players, ["A", "B"]);
}

#[test]
fn a_distinct_tile_ignores_repeats_of_an_item() {
    let board = [tile(1, (0, 0), &[100, 101, 102], CountMode::Distinct, 3)];
    let drops = [
        drop_of(1, "A", Some(1), 100, "2026-12-18T10:00:00Z"),
        drop_of(2, "A", Some(1), 100, "2026-12-18T11:00:00Z"),
        drop_of(3, "B", Some(1), 101, "2026-12-18T12:00:00Z"),
    ];
    let refs: Vec<&RecordedDrop> = drops.iter().collect();

    let progress = tile_progress(&board[0].tile, &refs);

    assert_eq!((progress.have, progress.required), (2, 3));
    assert!(!progress.is_done());
    assert_eq!(progress.drop_ids, [1, 3]);
}

#[test]
fn two_players_on_one_team_can_finish_a_tile_together() {
    let scored = score(&input(
        vec![tile(1, (1, 0), &[100, 101, 102], CountMode::Distinct, 3)],
        vec![team(1, "Red")],
        vec![
            drop_of(1, "A", Some(1), 100, "2026-12-18T10:00:00Z"),
            drop_of(2, "B", Some(1), 101, "2026-12-18T11:00:00Z"),
            drop_of(3, "B", Some(1), 102, "2026-12-18T12:00:00Z"),
        ],
    ));

    let red = &scored.teams[0];
    assert_eq!(red.points, 1);
    assert_eq!(red.progress[0].players, ["A", "B"]);
    assert_eq!(red.reached_at, Some(at("2026-12-18T12:00:00Z")));
}

#[test]
fn a_tile_finished_twice_still_scores_one_point() {
    let scored = score(&input(
        vec![tile(1, (0, 0), &[100], CountMode::Total, 1)],
        vec![team(1, "Red")],
        vec![
            drop_of(1, "A", Some(1), 100, "2026-12-18T10:00:00Z"),
            drop_of(2, "B", Some(1), 100, "2026-12-18T11:00:00Z"),
        ],
    ));

    let red = &scored.teams[0];
    assert_eq!((red.points, red.tiles_done), (1, 1));
    assert_eq!(red.progress[0].have, 2);
    assert_eq!(red.reached_at, Some(at("2026-12-18T10:00:00Z")));
}

#[test]
fn every_completed_tile_is_worth_one_point() {
    let scored = score(&input(
        vec![
            tile(1, (0, 0), &[100], CountMode::Total, 1),
            tile(2, (0, 1), &[101], CountMode::Total, 1),
        ],
        vec![team(1, "Red")],
        vec![
            drop_of(1, "A", Some(1), 100, "2026-12-18T10:00:00Z"),
            drop_of(2, "A", Some(1), 101, "2026-12-18T11:00:00Z"),
        ],
    ));

    assert_eq!(scored.teams[0].points, 2);
}

#[test]
fn a_drop_counts_for_every_tile_it_matches() {
    let scored = score(&input(
        vec![
            tile(1, (0, 0), &[100], CountMode::Total, 1),
            tile(2, (0, 1), &[100, 101], CountMode::Distinct, 1),
        ],
        vec![team(1, "Red")],
        vec![drop_of(1, "A", Some(1), 100, "2026-12-18T10:00:00Z")],
    ));

    assert_eq!(scored.teams[0].points, 2);
    assert_eq!(scored.drop_tiles[&1], [1, 2]);
}

#[test]
fn drops_only_count_for_the_team_of_the_player() {
    let scored = score(&input(
        vec![tile(1, (0, 0), &[100], CountMode::Total, 1)],
        vec![team(1, "Red"), team(2, "Blue")],
        vec![
            drop_of(1, "A", Some(2), 100, "2026-12-18T10:00:00Z"),
            drop_of(2, "Loner", None, 100, "2026-12-18T09:00:00Z"),
        ],
    ));

    assert_eq!(scored.team(2).unwrap().points, 1);
    assert_eq!(scored.team(1).unwrap().points, 0);
    assert!(!scored.drop_tiles.contains_key(&2));
}

#[test]
fn drops_matching_no_tile_count_for_nothing() {
    let scored = score(&input(
        vec![tile(1, (0, 0), &[100], CountMode::Total, 1)],
        vec![team(1, "Red")],
        vec![drop_of(1, "A", Some(1), 999, "2026-12-18T10:00:00Z")],
    ));

    assert_eq!(scored.teams[0].points, 0);
    assert!(scored.drop_tiles.is_empty());
}

#[test]
fn teams_rank_by_points_then_by_who_got_there_first() {
    let scored = score(&input(
        vec![
            tile(1, (0, 0), &[100], CountMode::Total, 1),
            tile(2, (0, 1), &[101], CountMode::Total, 1),
        ],
        vec![
            team(1, "Slow"),
            team(2, "Fast"),
            team(3, "Best"),
            team(4, "Idle"),
        ],
        vec![
            drop_of(1, "A", Some(1), 100, "2026-12-18T15:00:00Z"),
            drop_of(2, "B", Some(2), 100, "2026-12-18T11:00:00Z"),
            drop_of(3, "C", Some(3), 100, "2026-12-18T16:00:00Z"),
            drop_of(4, "C", Some(3), 101, "2026-12-18T17:00:00Z"),
        ],
    ));

    let order: Vec<(&str, usize, i64)> = scored
        .teams
        .iter()
        .map(|standing| (standing.team.name.as_str(), standing.rank, standing.points))
        .collect();
    assert_eq!(
        order,
        [
            ("Best", 1, 2),
            ("Fast", 2, 1),
            ("Slow", 3, 1),
            ("Idle", 4, 0)
        ]
    );
}

#[test]
fn teams_level_on_points_and_time_share_a_rank() {
    let scored = score(&input(
        vec![tile(1, (0, 0), &[100], CountMode::Total, 1)],
        vec![team(1, "Beta"), team(2, "Alpha"), team(3, "Gamma")],
        vec![
            drop_of(1, "A", Some(1), 100, "2026-12-18T10:00:00Z"),
            drop_of(2, "B", Some(2), 100, "2026-12-18T10:00:00Z"),
        ],
    ));

    let order: Vec<(&str, usize)> = scored
        .teams
        .iter()
        .map(|standing| (standing.team.name.as_str(), standing.rank))
        .collect();
    assert_eq!(order, [("Alpha", 1), ("Beta", 1), ("Gamma", 3)]);
}

/// A set tile counting items, whose set holds all of them.
fn set_tile(id: i64, cell: (i32, i32), items: &[i64], mode: CountMode, required: i32) -> BoardTile {
    let mut board_tile = tile(id, cell, items, mode, required);
    board_tile.tile.target = Target::Set {
        id: id * 100,
        name: format!("set {id}"),
        size: items.len() as i64,
    };
    board_tile
}

#[test]
fn excluding_pets_strips_them_from_boss_sets_only() {
    let pets: HashSet<i64> = [7, 8].into_iter().collect();
    let mut scoring = input(
        vec![
            set_tile(1, (0, 0), &[1, 2, 3, 7], CountMode::Total, 3),
            set_tile(2, (0, 1), &[1, 2, 3, 7], CountMode::Distinct, 4),
            set_tile(3, (0, 2), &[7, 8], CountMode::Total, 1),
            tile(4, (1, 0), &[7], CountMode::Total, 1),
            set_tile(5, (1, 1), &[4, 5, 6, 7], CountMode::Distinct, 2),
        ],
        vec![team(1, "Red")],
        vec![drop_of(1, "A", Some(1), 7, "2026-12-18T10:00:00Z")],
    );

    scoring.board.exclude_pets(&pets);

    let tiles = &scoring.board.tiles;
    assert_eq!(tiles[0].items, [1, 2, 3].into_iter().collect());
    assert_eq!(tiles[0].tile.required_count, 3);
    assert!(matches!(tiles[0].tile.target, Target::Set { size: 3, .. }));
    assert_eq!(tiles[1].tile.required_count, 3);
    assert_eq!(tiles[2].items, [7, 8].into_iter().collect());
    assert_eq!(tiles[3].items, [7].into_iter().collect());
    assert_eq!(tiles[4].tile.required_count, 2);
    assert_eq!(scoring.board.tiles_for(7), [3, 4]);

    let scored = score(&scoring);
    let red = scored.team(1).unwrap();
    assert_eq!(red.tiles_done, 2);
    assert_eq!(scored.drop_tiles[&1], [3, 4]);
}
