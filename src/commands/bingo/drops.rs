use std::collections::HashMap;

use poise::serenity_prelude as serenity;
use serenity::{CreateEmbed, CreateEmbedFooter};

use crate::commands::common::{
    author_id, autocomplete_bingo_name, db_id, find_bingo_or_reply, plural, reply_private,
};
use crate::commands::pagination::{PageView, page_count, paged_reply};
use crate::commands::team::{autocomplete_team_name, find_team_or_reply};
use crate::commands::tile::messages::cell_label;
use crate::db::{participants, scoring as score_data};
use crate::scoring::{self, Board, RecordedDrop};
use crate::state::{Context, Error};

const DROPS_PER_PAGE: usize = 10;

/// Whose drops to list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DropFilter {
    Participant(i64),
    Team(i64),
}

impl DropFilter {
    /// Whether a drop belongs in the list.
    fn includes(self, drop: &RecordedDrop) -> bool {
        match self {
            DropFilter::Participant(id) => drop.participant_id == id,
            DropFilter::Team(id) => drop.team_id == Some(id),
        }
    }
}

/// One line per drop: when, what, who, and the cells it counted toward.
///
/// A drop from a player on no team says so, a banked drop points to `/drop claim`, and one
/// matching no tile says it counted for nothing. A drop an admin added by hand names them.
pub fn drop_line(drop: &RecordedDrop, cells: Option<&[String]>, banked: bool) -> String {
    let added = drop
        .added_by
        .map(|admin| format!(" · added by <@{admin}>"))
        .unwrap_or_default();
    let counted = match (drop.team_id, cells) {
        (None, _) => "not on a team".to_string(),
        (Some(_), _) if banked => {
            "banked, fits more than one tile: claim it with `/drop claim`".to_string()
        }
        (Some(_), Some(cells)) if !cells.is_empty() => format!("counted for {}", cells.join(", ")),
        (Some(_), _) => "no tile".to_string(),
    };
    format!(
        "<t:{}:f> · **{}** · {} · {counted}{added}",
        drop.occurred_at.timestamp(),
        drop.item_name,
        drop.player
    )
}

/// The lines for the chosen drops, newest first, each naming the cells it counted toward.
pub fn drop_lines(
    board: &Board,
    drops: &[RecordedDrop],
    drop_tiles: &HashMap<i64, Vec<i64>>,
    banked: &[i64],
    filter: DropFilter,
) -> Vec<String> {
    let cells_by_tile: HashMap<i64, String> = board
        .tiles
        .iter()
        .map(|tile| (tile.tile.id, cell_label(tile.tile.row, tile.tile.column)))
        .collect();
    let mut chosen: Vec<&RecordedDrop> =
        drops.iter().filter(|drop| filter.includes(drop)).collect();
    chosen.sort_by_key(|drop| std::cmp::Reverse((drop.occurred_at, drop.id)));
    chosen
        .into_iter()
        .map(|drop| {
            let cells: Option<Vec<String>> = drop_tiles.get(&drop.id).map(|tiles| {
                tiles
                    .iter()
                    .filter_map(|tile| cells_by_tile.get(tile).cloned())
                    .collect()
            });
            drop_line(drop, cells.as_deref(), banked.contains(&drop.id))
        })
        .collect()
}

/// Lists recorded drops in a bingo, newest first, and which tiles each counted toward.
///
/// Give a `player` or a `team`, or neither to see your own drops. The reply is private and pages
/// ten drops at a time.
#[poise::command(slash_command, guild_only)]
pub async fn drops(
    ctx: Context<'_>,
    #[description = "The bingo"]
    #[autocomplete = "autocomplete_bingo_name"]
    bingo: String,
    #[description = "A player whose drops to show"] player: Option<serenity::User>,
    #[description = "A team whose drops to show"]
    #[autocomplete = "autocomplete_team_name"]
    team: Option<String>,
) -> Result<(), Error> {
    let Some(bingo) = find_bingo_or_reply(ctx, &bingo).await? else {
        return Ok(());
    };
    let pool = &ctx.data().db;
    let (filter, whose) = match (player, team) {
        (Some(_), Some(_)) => {
            return reply_private(ctx, "Give a player or a team, not both.").await;
        }
        (None, Some(name)) => match find_team_or_reply(ctx, &bingo, &name).await? {
            Some(team) => (DropFilter::Team(team.id), team.name),
            None => return Ok(()),
        },
        (player, None) => {
            let discord_id = match &player {
                Some(user) => db_id(user.id)?,
                None => author_id(ctx)?,
            };
            match participants::find(pool, bingo.id, discord_id).await? {
                Some(participant) => (
                    DropFilter::Participant(participant.id),
                    participant
                        .runescape_name
                        .unwrap_or_else(|| format!("<@{discord_id}>")),
                ),
                None if player.is_some() => {
                    return reply_private(
                        ctx,
                        format!("<@{discord_id}> has not joined **{}**.", bingo.name),
                    )
                    .await;
                }
                None => {
                    return reply_private(
                        ctx,
                        format!(
                            "You have not joined **{}**. Pick a `player` or `team` to see their drops.",
                            bingo.name
                        ),
                    )
                    .await;
                }
            }
        }
    };

    let input = score_data::load(pool, &bingo).await?;
    let standings = scoring::score(&input);
    let lines = drop_lines(
        &input.board,
        &input.drops,
        &standings.drop_tiles,
        &standings.banked,
        filter,
    );
    let title = format!("Drops · {} · {whose}", bingo.name);
    let total = lines.len();
    paged_reply(ctx, |page| {
        let start = page.max(0) as usize * DROPS_PER_PAGE;
        let shown = lines
            .iter()
            .skip(start)
            .take(DROPS_PER_PAGE)
            .cloned()
            .collect::<Vec<_>>()
            .join("\n");
        let description = if shown.is_empty() {
            "No drops recorded yet.".to_string()
        } else {
            shown
        };
        let view = PageView {
            embed: CreateEmbed::new()
                .title(title.clone())
                .description(description)
                .footer(CreateEmbedFooter::new(format!(
                    "{} · page {} of {}",
                    plural(total as i64, "drop"),
                    page + 1,
                    page_count(total as i64, DROPS_PER_PAGE as i64)
                ))),
            total_pages: page_count(total as i64, DROPS_PER_PAGE as i64),
        };
        async move { Ok(view) }
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::count_mode::CountMode;
    use crate::db::tiles::{Target, Tile};
    use crate::scoring::BoardTile;

    fn recorded(
        id: i64,
        participant: i64,
        team: Option<i64>,
        item: &str,
        when: &str,
    ) -> RecordedDrop {
        RecordedDrop {
            id,
            participant_id: participant,
            player: format!("P{participant}"),
            team_id: team,
            item_id: id,
            item_name: item.to_string(),
            occurred_at: when.parse().unwrap(),
            added_by: None,
        }
    }

    fn board() -> Board {
        let tile = |id: i64, column: i32| BoardTile {
            tile: Tile {
                id,
                row: 0,
                column,
                target: Target::Item {
                    id,
                    name: "x".to_string(),
                },
                count_mode: CountMode::Total,
                required_count: 1,
                label: None,
                detail: None,
                art: None,
            },
            items: Default::default(),
        };
        Board {
            rows: 1,
            columns: 2,
            tiles: vec![tile(10, 0), tile(11, 1)],
        }
    }

    #[test]
    fn drops_list_newest_first_with_the_cells_they_counted_for() {
        let drops = [
            recorded(1, 5, Some(1), "Glacor core", "2026-12-18T10:00:00Z"),
            recorded(2, 5, Some(1), "Bandos hilt", "2026-12-18T12:00:00Z"),
            recorded(3, 6, Some(1), "Other", "2026-12-18T13:00:00Z"),
        ];
        let drop_tiles = HashMap::from([(1, vec![10, 11])]);

        let lines = drop_lines(
            &board(),
            &drops,
            &drop_tiles,
            &[],
            DropFilter::Participant(5),
        );

        assert_eq!(lines.len(), 2);
        assert!(lines[0].contains("**Bandos hilt** · P5 · no tile"));
        assert!(lines[1].contains("**Glacor core** · P5 · counted for R1 C1, R1 C2"));
    }

    #[test]
    fn a_team_filter_takes_every_member_and_skips_others() {
        let drops = [
            recorded(1, 5, Some(1), "A", "2026-12-18T10:00:00Z"),
            recorded(2, 6, Some(1), "B", "2026-12-18T11:00:00Z"),
            recorded(3, 7, Some(2), "C", "2026-12-18T12:00:00Z"),
        ];

        let lines = drop_lines(&board(), &drops, &HashMap::new(), &[], DropFilter::Team(1));

        assert_eq!(lines.len(), 2);
    }

    #[test]
    fn a_drop_from_a_player_on_no_team_says_so() {
        let drop = recorded(1, 5, None, "A", "2026-12-18T10:00:00Z");

        assert!(drop_line(&drop, None, false).ends_with("· not on a team"));
    }

    #[test]
    fn a_banked_drop_points_to_drop_claim() {
        let drop = recorded(1, 5, Some(1), "A", "2026-12-18T10:00:00Z");

        assert!(drop_line(&drop, None, true).contains("claim it with `/drop claim`"));
    }

    #[test]
    fn a_drop_added_by_hand_names_the_admin() {
        let mut drop = recorded(1, 5, Some(1), "A", "2026-12-18T10:00:00Z");
        assert!(!drop_line(&drop, None, false).contains("added by"));

        drop.added_by = Some(99);
        assert!(drop_line(&drop, None, false).ends_with("· no tile · added by <@99>"));
    }
}
