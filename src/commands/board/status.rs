use poise::serenity_prelude as serenity;
use serenity::{CreateEmbed, CreateEmbedFooter};

use crate::commands::board::grid::render_grid;
use crate::commands::common::{
    author_id, autocomplete_bingo_name, find_bingo_or_reply, plural, reply_private,
};
use crate::commands::team::{autocomplete_team_name, find_team_or_reply};
use crate::commands::tile::messages::cell_label;
use crate::db::{participants, scoring as score_data, teams};
use crate::scoring::progress::TileProgress;
use crate::scoring::{self, AwardKind, Board, BoardTile, ScoringInput, Standings, TeamStanding};
use crate::state::{Context, Error};

const MAX_DESCRIPTION_CHARS: usize = 4000;
const DONE_MARK: &str = "✅";
const OPEN_MARK: &str = "⬜";

/// The name a tile is shown by: its label, or its item or set name.
pub fn tile_name(tile: &BoardTile) -> String {
    tile.tile
        .label
        .clone()
        .unwrap_or_else(|| tile.tile.target.name().to_string())
}

/// What each grid cell shows for a team: a tick and the name when done, otherwise the progress
/// and the name, such as `1/4 GWD1 Hilts`. Empty cells stay empty.
fn status_cells(board: &Board, standing: &TeamStanding) -> Vec<Option<String>> {
    let rows = board.rows.max(0) as usize;
    let columns = board.columns.max(0) as usize;
    let mut cells = vec![None; rows * columns];
    for (tile, progress) in board.tiles.iter().zip(&standing.progress) {
        let index = tile.tile.row as usize * columns + tile.tile.column as usize;
        if let Some(cell) = cells.get_mut(index) {
            let name = tile_name(tile);
            *cell = Some(if progress.is_done() {
                format!("✓ {name}")
            } else {
                format!("{}/{} {name}", progress.have, progress.required)
            });
        }
    }
    cells
}

/// One line per tile for a team: the cell, done or not, the name, the count and who contributed.
fn progress_line(tile: &BoardTile, progress: &TileProgress) -> String {
    let mark = if progress.is_done() {
        DONE_MARK
    } else {
        OPEN_MARK
    };
    let mut line = format!(
        "`{}` {mark} **{}** · {}/{}",
        cell_label(tile.tile.row, tile.tile.column),
        tile_name(tile),
        progress.have,
        progress.required
    );
    if !progress.players.is_empty() {
        line.push_str(&format!(" · {}", progress.players.join(", ")));
    }
    line
}

/// A team's score in one line: points, tiles done and rank.
pub fn score_line(standing: &TeamStanding, tile_count: usize, team_count: usize) -> String {
    format!(
        "**{}** · {} of {} done · rank {} of {team_count}",
        plural(standing.points, "point"),
        standing.tiles_done,
        plural(tile_count as i64, "tile"),
        standing.rank
    )
}

/// The bonus awards a team earned, such as `Row 2 +1 · Blackout +10`, or None without any.
pub fn bonus_line(standing: &TeamStanding) -> Option<String> {
    let bonuses: Vec<String> = standing
        .awards
        .iter()
        .filter_map(|award| {
            let name = match award.kind {
                AwardKind::Tile { .. } => return None,
                AwardKind::Row { row } => format!("Row {}", row + 1),
                AwardKind::Column { column } => format!("Column {}", column + 1),
                AwardKind::Blackout => "Blackout".to_string(),
            };
            Some(format!("{name} +{}", award.points))
        })
        .collect();
    (!bonuses.is_empty()).then(|| format!("Bonuses: {}", bonuses.join(" · ")))
}

/// The text of `/board status`: the grid when it fits, the score and bonuses, the team's banked
/// drops waiting for a claim, then a line per tile.
///
/// The tile lines are cut off with a count of the ones left out so the text stays under
/// Discord's embed limit.
pub fn status_text(
    board: &Board,
    standing: &TeamStanding,
    team_count: usize,
    banked: usize,
) -> String {
    let mut text = render_grid(
        board.rows.max(0) as usize,
        board.columns.max(0) as usize,
        &status_cells(board, standing),
    )
    .map(|grid| format!("{grid}\n"))
    .unwrap_or_default();
    text.push_str(&score_line(standing, board.tiles.len(), team_count));
    if let Some(bonuses) = bonus_line(standing) {
        text.push('\n');
        text.push_str(&bonuses);
    }
    if banked > 0 {
        text.push_str(&format!(
            "\n{} waiting for `/drop claim`, each fits more than one tile",
            plural(banked as i64, "banked drop")
        ));
    }
    text.push_str("\n\n");

    let mut shown = 0;
    for (tile, progress) in board.tiles.iter().zip(&standing.progress) {
        let line = progress_line(tile, progress);
        if text.chars().count() + line.chars().count() + 1 > MAX_DESCRIPTION_CHARS {
            break;
        }
        text.push_str(&line);
        text.push('\n');
        shown += 1;
    }
    if shown < board.tiles.len() {
        text.push_str(&format!("…and {} more", board.tiles.len() - shown));
    }
    text.trim_end().to_string()
}

/// How many of a team's drops are banked waiting for a claim.
pub fn banked_for_team(input: &ScoringInput, standings: &Standings, team_id: i64) -> usize {
    input
        .drops
        .iter()
        .filter(|drop| drop.team_id == Some(team_id) && standings.banked.contains(&drop.id))
        .count()
}

/// Shows a team's board: which tiles are done, progress on the rest, and the team's score.
///
/// Each tile line also names who contributed, and the score line gives the team's rank. Without
/// `team`, shows the team of the person running it. Every completed tile is worth one
/// point, and drops recorded before a player was removed still count.
#[poise::command(slash_command, guild_only)]
pub async fn status(
    ctx: Context<'_>,
    #[description = "The bingo"]
    #[autocomplete = "autocomplete_bingo_name"]
    bingo: String,
    #[description = "The team (default your own)"]
    #[autocomplete = "autocomplete_team_name"]
    team: Option<String>,
) -> Result<(), Error> {
    let Some(bingo) = find_bingo_or_reply(ctx, &bingo).await? else {
        return Ok(());
    };
    let pool = &ctx.data().db;
    let team = match team {
        Some(name) => match find_team_or_reply(ctx, &bingo, &name).await? {
            Some(team) => team,
            None => return Ok(()),
        },
        None => {
            let own = match participants::find(pool, bingo.id, author_id(ctx)?).await? {
                Some(participant) => teams::team_of(pool, participant.id).await?,
                None => None,
            };
            match own {
                Some(team) => team,
                None => {
                    return reply_private(
                        ctx,
                        format!(
                            "You are not on a team in **{}**. Pick a `team` to see its board.",
                            bingo.name
                        ),
                    )
                    .await;
                }
            }
        }
    };

    let input = score_data::load(pool, &bingo).await?;
    if input.board.tiles.is_empty() {
        return reply_private(
            ctx,
            format!(
                "**{}** has no board yet. An admin can build one with `/board create`.",
                bingo.name
            ),
        )
        .await;
    }
    let standings = scoring::score(&input);
    let Some(standing) = standings.team(team.id) else {
        return reply_private(
            ctx,
            format!("**{}** has no team **{}**.", bingo.name, team.name),
        )
        .await;
    };

    let embed = CreateEmbed::new()
        .title(format!("{} · {}", bingo.name, team.name))
        .description(status_text(
            &input.board,
            standing,
            standings.teams.len(),
            banked_for_team(&input, &standings, team.id),
        ))
        .footer(CreateEmbedFooter::new(
            "Each completed tile is worth 1 point, plus any ruleset bonuses",
        ));
    ctx.send(poise::CreateReply::default().embed(embed)).await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::count_mode::CountMode;
    use crate::db::tiles::{Target, Tile};
    use crate::scoring::{RecordedDrop, TeamInfo, score};

    fn board_tile(id: i64, row: i32, column: i32, item: i64, label: Option<&str>) -> BoardTile {
        BoardTile {
            tile: Tile {
                id,
                row,
                column,
                target: Target::Item {
                    id: item,
                    name: format!("Item {item}"),
                },
                count_mode: CountMode::Total,
                required_count: 1,
                label: label.map(str::to_string),
            },
            items: [item].into_iter().collect(),
        }
    }

    fn scored() -> (Board, Vec<TeamStanding>) {
        let board = Board {
            rows: 1,
            columns: 3,
            tiles: vec![
                board_tile(1, 0, 0, 100, Some("Core")),
                board_tile(2, 0, 1, 101, None),
            ],
        };
        let input = ScoringInput {
            board: board.clone(),
            teams: vec![
                TeamInfo {
                    id: 1,
                    name: "Red".to_string(),
                },
                TeamInfo {
                    id: 2,
                    name: "Blue".to_string(),
                },
            ],
            drops: vec![RecordedDrop {
                id: 1,
                participant_id: 1,
                player: "Sharkina".to_string(),
                team_id: Some(1),
                item_id: 100,
                item_name: "Item 100".to_string(),
                occurred_at: "2026-12-18T10:00:00Z".parse().unwrap(),
            }],
            rulesets: Vec::new(),
            claims: Default::default(),
        };
        (board, score(&input).teams)
    }

    #[test]
    fn the_grid_ticks_done_tiles_and_shows_progress_on_the_rest() {
        let (board, teams) = scored();

        let cells = status_cells(&board, &teams[0]);

        assert_eq!(
            cells,
            [
                Some("✓ Core".to_string()),
                Some("0/1 Item 101".to_string()),
                None
            ]
        );
    }

    #[test]
    fn the_text_has_the_score_then_a_line_per_tile_with_contributors() {
        let (board, teams) = scored();

        let text = status_text(&board, &teams[0], 2, 0);

        assert!(text.starts_with("```"));
        assert!(text.contains("**1 point** · 1 of 2 tiles done · rank 1 of 2"));
        assert!(text.contains("`R1 C1` ✅ **Core** · 1/1 · Sharkina"));
        assert!(text.contains("`R1 C2` ⬜ **Item 101** · 0/1"));
    }

    #[test]
    fn a_team_with_nothing_shows_zero_points_and_its_rank() {
        let (board, teams) = scored();

        assert_eq!(
            score_line(&teams[1], board.tiles.len(), 2),
            "**0 points** · 0 of 2 tiles done · rank 2 of 2"
        );
    }

    #[test]
    fn bonuses_and_banked_drops_get_their_own_lines() {
        let (board, mut teams) = scored();
        teams[0].awards.push(crate::scoring::Award {
            kind: AwardKind::Row { row: 1 },
            points: 2,
            earned_at: "2026-12-18T10:00:00Z".parse().unwrap(),
        });

        let text = status_text(&board, &teams[0], 2, 3);

        assert!(text.contains("\nBonuses: Row 2 +2\n"));
        assert!(text.contains("3 banked drops waiting for `/drop claim`"));
        assert_eq!(bonus_line(&teams[1]), None);
    }
}
