use poise::serenity_prelude as serenity;
use serenity::{CreateEmbed, CreateEmbedFooter};

use crate::commands::common::{
    autocomplete_bingo_name, find_bingo_or_reply, plural, reply_private,
};
use crate::db::scoring as score_data;
use crate::scoring::{self, TeamStanding};
use crate::state::{Context, Error};

const MAX_DESCRIPTION_CHARS: usize = 4000;

/// One leaderboard line: rank, team, points, tiles done and when the team reached its score.
///
/// Teams sharing a rank are marked with `=` so a tie is visible.
pub fn standing_line(standing: &TeamStanding, tied: bool, tile_count: usize) -> String {
    let rank = if tied {
        format!("={}", standing.rank)
    } else {
        standing.rank.to_string()
    };
    let mut line = format!(
        "**{rank}.** {} · **{}** · {}/{} tiles",
        standing.team.name,
        plural(standing.points, "point"),
        standing.tiles_done,
        tile_count
    );
    match standing.reached_at {
        Some(at) => line.push_str(&format!(" · reached <t:{}:f>", at.timestamp())),
        None => line.push_str(" · no points yet"),
    }
    line
}

/// The leaderboard text: one line per team in rank order, cut to fit Discord's embed limit.
pub fn leaderboard_text(teams: &[TeamStanding], tile_count: usize) -> String {
    let mut text = String::new();
    for standing in teams {
        let tied = teams
            .iter()
            .filter(|other| other.rank == standing.rank)
            .count()
            > 1;
        let line = standing_line(standing, tied, tile_count);
        if text.chars().count() + line.chars().count() + 1 > MAX_DESCRIPTION_CHARS {
            text.push('…');
            break;
        }
        text.push_str(&line);
        text.push('\n');
    }
    text.trim_end().to_string()
}

/// Ranks the teams of a bingo in the channel.
///
/// Teams are ordered by points, then by who reached their score first. Every completed tile is
/// worth one point.
#[poise::command(slash_command, guild_only)]
pub async fn leaderboard(
    ctx: Context<'_>,
    #[description = "The bingo"]
    #[autocomplete = "autocomplete_bingo_name"]
    bingo: String,
) -> Result<(), Error> {
    let Some(bingo) = find_bingo_or_reply(ctx, &bingo).await? else {
        return Ok(());
    };
    let input = score_data::load(&ctx.data().db, &bingo).await?;
    if input.teams.is_empty() {
        return reply_private(
            ctx,
            format!(
                "**{}** has no teams yet. An admin can add them with `/team create`.",
                bingo.name
            ),
        )
        .await;
    }
    let standings = scoring::score(&input);
    let embed = CreateEmbed::new()
        .title(format!("Leaderboard · {}", bingo.name))
        .description(leaderboard_text(&standings.teams, input.board.tiles.len()))
        .footer(CreateEmbedFooter::new(
            "Ties go to the team that reached its score first",
        ));
    ctx.send(poise::CreateReply::default().embed(embed)).await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scoring::TeamInfo;

    fn standing(name: &str, rank: usize, points: i64, reached: Option<&str>) -> TeamStanding {
        TeamStanding {
            team: TeamInfo {
                id: rank as i64,
                name: name.to_string(),
            },
            rank,
            points,
            tiles_done: points as usize,
            reached_at: reached.map(|at| at.parse().unwrap()),
            progress: Vec::new(),
            awards: Vec::new(),
        }
    }

    #[test]
    fn each_team_gets_a_line_in_rank_order() {
        let teams = [
            standing("test 2", 1, 3, Some("2026-12-18T17:55:00Z")),
            standing("test 1", 2, 2, Some("2026-12-18T21:35:00Z")),
            standing("idle", 3, 0, None),
        ];

        let text = leaderboard_text(&teams, 9);

        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines.len(), 3);
        assert!(lines[0].starts_with("**1.** test 2 · **3 points** · 3/9 tiles · reached <t:"));
        assert!(lines[1].starts_with("**2.** test 1 · **2 points**"));
        assert_eq!(
            lines[2],
            "**3.** idle · **0 points** · 0/9 tiles · no points yet"
        );
    }

    #[test]
    fn tied_teams_are_marked() {
        let teams = [
            standing("Alpha", 1, 1, Some("2026-12-18T10:00:00Z")),
            standing("Beta", 1, 1, Some("2026-12-18T10:00:00Z")),
        ];

        let text = leaderboard_text(&teams, 1);

        assert!(text.lines().all(|line| line.starts_with("**=1.**")));
    }
}
