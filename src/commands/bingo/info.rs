use chrono::{DateTime, Utc};
use poise::serenity_prelude as serenity;
use serenity::CreateEmbed;

use crate::commands::bingo::summary::{fee_summary, status_label};
use crate::commands::common::{autocomplete_bingo_name, find_bingo_or_reply};
use crate::commands::money::format_gp;
use crate::commands::ruleset::ruleset_lines;
use crate::db::bingos::{self, Bingo, BingoStats};
use crate::db::rulesets;
use crate::scoring::rulesets::Ruleset;
use crate::state::{Context, Error};

/// The embed `/bingo info` shows for one bingo.
fn info_embed(
    bingo: &Bingo,
    stats: &BingoStats,
    rulesets: &[Ruleset],
    now: DateTime<Utc>,
) -> CreateEmbed {
    let cells = i64::from(bingo.board_rows) * i64::from(bingo.board_columns);
    let players = if stats.participants == 1 {
        "player"
    } else {
        "players"
    };

    let mut embed = CreateEmbed::new()
        .title(&bingo.name)
        .description(format!(
            "**{}**\nStarts <t:{}:F>\nEnds <t:{}:F>",
            status_label(bingo.status_at(now)),
            bingo.starts_at.timestamp(),
            bingo.ends_at.timestamp(),
        ))
        .field(
            "Board",
            format!(
                "{} rows x {} columns ({cells} cells)",
                bingo.board_rows, bingo.board_columns
            ),
            false,
        )
        .field(
            "Players",
            format!(
                "{} {players}, {} with a RuneScape name",
                stats.participants, stats.linked_players
            ),
            false,
        )
        .field("Teams", teams_summary(bingo, stats), true)
        .field("Tiles", format!("{} of {cells} filled", stats.tiles), true)
        .field("Rulesets", ruleset_lines(rulesets), false);

    let fees = fee_summary(bingo.member_fee, bingo.guest_fee);
    if let Some(fees) = &fees {
        embed = embed.field("Entry fee", fees, false);
    }
    if let Some(payments) = payment_summary(stats, fees.is_some()) {
        embed = embed.field("Payments", payments, false);
    }
    embed
}

/// The team count, with the team size when the bingo has one.
fn teams_summary(bingo: &Bingo, stats: &BingoStats) -> String {
    match bingo.team_size {
        Some(size) => format!("{} (up to {size} players each)", stats.teams),
        None => stats.teams.to_string(),
    }
}

/// The money side of a bingo, or nothing when there is neither an entry fee nor a donation.
///
/// With an entry fee, the first line says how many players have paid and how much has been
/// collected against what is expected. When there are donations, they follow on their own line
/// together with the total of fees and donations.
fn payment_summary(stats: &BingoStats, has_fees: bool) -> Option<String> {
    let mut lines = Vec::new();
    if has_fees {
        lines.push(format!(
            "{} of {} players paid · {} of {} collected",
            stats.paid_players,
            stats.participants,
            format_gp(stats.collected_fees),
            format_gp(stats.expected_fees)
        ));
    }
    if stats.donations > 0 {
        lines.push(format!("Donations: {}", format_gp(stats.donations)));
        lines.push(format!(
            "Total: {}",
            format_gp(stats.collected_fees + stats.donations)
        ));
    }
    (!lines.is_empty()).then(|| lines.join("\n"))
}

/// Shows one bingo's dates, status, board size and how much is set up.
///
/// Times are Discord timestamps, shown in each reader's own timezone. The reply is private to
/// the person who ran the command.
#[poise::command(slash_command, guild_only)]
pub async fn info(
    ctx: Context<'_>,
    #[description = "Name of the bingo"]
    #[autocomplete = "autocomplete_bingo_name"]
    name: String,
) -> Result<(), Error> {
    let Some(bingo) = find_bingo_or_reply(ctx, &name).await? else {
        return Ok(());
    };

    let stats = bingos::stats(&ctx.data().db, bingo.id).await?;
    let active = rulesets::list(&ctx.data().db, bingo.id).await?;
    ctx.send(
        poise::CreateReply::default()
            .embed(info_embed(&bingo, &stats, &active, Utc::now()))
            .ephemeral(true),
    )
    .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stats(collected_fees: i64, donations: i64) -> BingoStats {
        BingoStats {
            participants: 4,
            linked_players: 3,
            teams: 0,
            tiles: 0,
            paid_players: 2,
            expected_fees: 14_000_000,
            collected_fees,
            donations,
        }
    }

    #[test]
    fn the_payment_summary_compares_collected_with_expected() {
        assert_eq!(
            payment_summary(&stats(7_000_000, 0), true).unwrap(),
            "2 of 4 players paid · 7,000,000 gp of 14,000,000 gp collected"
        );
    }

    #[test]
    fn donations_get_their_own_line_and_a_total_with_the_fees() {
        assert_eq!(
            payment_summary(&stats(7_000_000, 3_000_000), true).unwrap(),
            "2 of 4 players paid · 7,000,000 gp of 14,000,000 gp collected\nDonations: 3,000,000 gp\nTotal: 10,000,000 gp"
        );
    }

    #[test]
    fn a_free_bingo_shows_only_its_donations() {
        assert_eq!(
            payment_summary(&stats(0, 3_000_000), false).unwrap(),
            "Donations: 3,000,000 gp\nTotal: 3,000,000 gp"
        );
    }

    #[test]
    fn a_free_bingo_without_donations_has_no_payment_summary() {
        assert_eq!(payment_summary(&stats(0, 0), false), None);
    }

    #[test]
    fn the_teams_field_mentions_the_team_size_only_when_there_is_one() {
        let mut counted = stats(0, 0);
        counted.teams = 3;
        let mut sized = crate::test_support::bingo();
        assert_eq!(teams_summary(&sized, &counted), "3");

        sized.team_size = Some(4);
        assert_eq!(teams_summary(&sized, &counted), "3 (up to 4 players each)");
    }
}
