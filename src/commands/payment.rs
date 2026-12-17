use poise::serenity_prelude as serenity;
use serenity::{CreateEmbed, CreateEmbedFooter};

use crate::commands::bingo::{autocomplete_bingo_name, find_bingo_or_reply};
use crate::commands::donation::{donation, donation_remove, donations};
use crate::commands::money::{format_gp, format_gp_short};
use crate::commands::pagination::{PageView, page_count, paged_reply};
use crate::db::bingos::Bingo;
use crate::db::participants::{self, Participant, PaymentOutcome};
use crate::state::{Context, Error};

const PLAYERS_PER_PAGE: i64 = 10;

/// Which players `/payment list` shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, poise::ChoiceParameter)]
pub enum PaymentFilter {
    Paid,
    Unpaid,
}

impl PaymentFilter {
    /// The value the participant queries use for this filter.
    fn as_paid_flag(self) -> bool {
        self == PaymentFilter::Paid
    }
}

/// Track which players have paid their bingo entry fee.
///
/// Requires Manage Server or a role named `bingo_admin`. The check is on this group, and poise
/// runs it for every subcommand.
#[poise::command(
    slash_command,
    guild_only,
    check = "crate::commands::access::bingo_admin",
    subcommands(
        "verify",
        "unverify",
        "list",
        "donation",
        "donations",
        "donation_remove"
    ),
    subcommand_required
)]
pub async fn payment(_ctx: Context<'_>) -> Result<(), Error> {
    Ok(())
}

/// The rate name for a player: clan member or guest.
fn rate_label(is_clan_member: bool) -> &'static str {
    if is_clan_member {
        "clan member"
    } else {
        "guest"
    }
}

/// The reply to `/payment verify`.
///
/// `rate_changed_to` is set when the admin corrected the player's clan membership in the same
/// command.
fn verify_message(
    discord_id: i64,
    bingo: &Bingo,
    is_clan_member: bool,
    outcome: &PaymentOutcome,
    rate_changed_to: Option<bool>,
) -> String {
    let fee = bingo.fee_for(is_clan_member);
    let mut text = match outcome {
        PaymentOutcome::MarkedPaid => format!(
            "Marked <@{discord_id}> as paid for **{}**. Entry fee: {} ({}).",
            bingo.name,
            format_gp(fee),
            rate_label(is_clan_member)
        ),
        PaymentOutcome::AlreadyPaid(paid_at) => format!(
            "<@{discord_id}> was already marked as paid for **{}** on <t:{}:F>. Nothing was changed.",
            bingo.name,
            paid_at.timestamp()
        ),
    };

    if let Some(now_member) = rate_changed_to {
        text.push_str(&format!(
            "\nTheir rate was changed to {}.",
            rate_label(now_member)
        ));
    }
    text
}

/// One line of `/payment list`: the player, their RuneScape name, rate, fee and paid status.
///
/// The fee uses the compact K, M and B form, which never rounds.
fn payment_line(bingo: &Bingo, participant: &Participant) -> String {
    let name = participant
        .runescape_name
        .as_deref()
        .unwrap_or("no name linked");
    let status = match participant.paid_at {
        Some(paid_at) => format!("Paid <t:{}:d>", paid_at.timestamp()),
        None => "Unpaid".to_string(),
    };

    let removed = if participant.is_removed() {
        " · Removed"
    } else {
        ""
    };

    format!(
        "<@{}> · {name} · {} · {} · {status}{removed}",
        participant.discord_id,
        rate_label(participant.is_clan_member),
        format_gp_short(bingo.fee_for(participant.is_clan_member)),
    )
}

/// Marks a player's entry fee as paid.
///
/// Records who verified it and when. If you give `clan_member`, the player's rate is corrected
/// first, so the fee shown is the one they owed. Marking someone who is already paid changes
/// nothing. The reply is private.
#[poise::command(slash_command, guild_only)]
pub async fn verify(
    ctx: Context<'_>,
    #[description = "The bingo"]
    #[autocomplete = "autocomplete_bingo_name"]
    bingo: String,
    #[description = "The player who paid"] player: serenity::User,
    #[description = "Correct whether they are a clan member, which sets their fee"]
    clan_member: Option<bool>,
) -> Result<(), Error> {
    let Some(bingo) = find_bingo_or_reply(ctx, &bingo).await? else {
        return Ok(());
    };
    let pool = &ctx.data().db;
    let player_id = i64::try_from(player.id.get())?;

    let Some(participant) = participants::find(pool, bingo.id, player_id).await? else {
        return reply_private(
            ctx,
            format!("<@{player_id}> has not joined **{}**.", bingo.name),
        )
        .await;
    };

    let rate_changed_to = clan_member.filter(|wanted| *wanted != participant.is_clan_member);
    if let Some(wanted) = rate_changed_to {
        participants::set_clan_member(pool, participant.id, wanted).await?;
    }
    let is_clan_member = clan_member.unwrap_or(participant.is_clan_member);

    let admin_id = i64::try_from(ctx.author().id.get())?;
    let outcome = participants::mark_paid(pool, participant.id, admin_id).await?;

    reply_private(
        ctx,
        verify_message(player_id, &bingo, is_clan_member, &outcome, rate_changed_to),
    )
    .await
}

/// Clears a player's paid mark, for example after a mistake. The reply is private.
#[poise::command(slash_command, guild_only)]
pub async fn unverify(
    ctx: Context<'_>,
    #[description = "The bingo"]
    #[autocomplete = "autocomplete_bingo_name"]
    bingo: String,
    #[description = "The player to mark as unpaid"] player: serenity::User,
) -> Result<(), Error> {
    let Some(bingo) = find_bingo_or_reply(ctx, &bingo).await? else {
        return Ok(());
    };
    let pool = &ctx.data().db;
    let player_id = i64::try_from(player.id.get())?;

    let Some(participant) = participants::find(pool, bingo.id, player_id).await? else {
        return reply_private(
            ctx,
            format!("<@{player_id}> has not joined **{}**.", bingo.name),
        )
        .await;
    };

    let text = if participants::mark_unpaid(pool, participant.id).await? {
        format!("Marked <@{player_id}> as unpaid for **{}**.", bingo.name)
    } else {
        format!(
            "<@{player_id}> was not marked as paid for **{}**. Nothing was changed.",
            bingo.name
        )
    };
    reply_private(ctx, text).await
}

/// Lists a bingo's players with their rate, fee and whether they have paid, ten to a page.
///
/// The reply is private.
#[poise::command(slash_command, guild_only)]
pub async fn list(
    ctx: Context<'_>,
    #[description = "The bingo"]
    #[autocomplete = "autocomplete_bingo_name"]
    bingo: String,
    #[description = "Only show players who have paid, or who have not"] show: Option<PaymentFilter>,
) -> Result<(), Error> {
    let Some(bingo) = find_bingo_or_reply(ctx, &bingo).await? else {
        return Ok(());
    };
    let pool = &ctx.data().db;
    let paid = show.map(PaymentFilter::as_paid_flag);

    if participants::count_for_bingo(pool, bingo.id, paid).await? == 0 {
        return reply_private(ctx, "No players to show.".to_string()).await;
    }

    let bingo = &bingo;
    paged_reply(ctx, move |page| async move {
        let total = participants::count_for_bingo(pool, bingo.id, paid).await?;
        let total_pages = page_count(total, PLAYERS_PER_PAGE);
        let players = participants::list_for_bingo(
            pool,
            bingo.id,
            paid,
            PLAYERS_PER_PAGE,
            page * PLAYERS_PER_PAGE,
        )
        .await?;

        let lines = players
            .iter()
            .map(|player| payment_line(bingo, player))
            .collect::<Vec<_>>()
            .join("\n");
        let embed = CreateEmbed::new()
            .title(format!("Payments: {}", bingo.name))
            .description(lines)
            .footer(CreateEmbedFooter::new(format!(
                "Page {} of {total_pages} · {total} players",
                page + 1
            )));
        Ok(PageView { embed, total_pages })
    })
    .await
}

/// Sends a private text reply.
pub(crate) async fn reply_private(ctx: Context<'_>, text: String) -> Result<(), Error> {
    ctx.send(poise::CreateReply::default().content(text).ephemeral(true))
        .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use chrono::{DateTime, Utc};

    use super::*;

    fn at(timestamp: &str) -> DateTime<Utc> {
        timestamp.parse().unwrap()
    }

    fn bingo() -> Bingo {
        Bingo {
            id: 1,
            name: "Winter".to_string(),
            guild_id: 1,
            starts_at: at("2026-12-03T00:00:00Z"),
            ends_at: at("2027-01-03T00:00:00Z"),
            board_rows: 3,
            board_columns: 3,
            member_fee: 2_000_000,
            guest_fee: 5_000_000,
        }
    }

    fn participant(is_clan_member: bool, name: Option<&str>, paid: bool) -> Participant {
        Participant {
            id: 1,
            bingo_id: 1,
            discord_id: 42,
            runescape_name: name.map(str::to_string),
            created_at: at("2026-12-03T00:00:00Z"),
            is_clan_member,
            paid_at: paid.then(|| at("2026-12-04T00:00:00Z")),
            paid_by: paid.then_some(99),
            removed_at: None,
            removed_by: None,
            rejoined_at: None,
        }
    }

    #[test]
    fn the_filter_maps_to_the_paid_flag() {
        assert!(PaymentFilter::Paid.as_paid_flag());
        assert!(!PaymentFilter::Unpaid.as_paid_flag());
    }

    #[test]
    fn verifying_states_the_player_the_bingo_and_the_fee_that_applied() {
        let text = verify_message(42, &bingo(), false, &PaymentOutcome::MarkedPaid, None);

        assert!(text.contains("<@42>"));
        assert!(text.contains("**Winter**"));
        assert!(text.contains("5,000,000 gp"));
        assert!(text.contains("guest"));
        assert!(!text.contains("changed"));
    }

    #[test]
    fn verifying_with_a_corrected_rate_uses_the_new_fee_and_says_so() {
        let text = verify_message(42, &bingo(), true, &PaymentOutcome::MarkedPaid, Some(true));

        assert!(text.contains("2,000,000 gp"));
        assert!(text.contains("Their rate was changed to clan member."));
    }

    #[test]
    fn verifying_someone_already_paid_says_when_and_changes_nothing() {
        let paid_at = at("2026-12-04T00:00:00Z");

        let text = verify_message(
            42,
            &bingo(),
            false,
            &PaymentOutcome::AlreadyPaid(paid_at),
            None,
        );

        assert!(text.contains("already marked as paid"));
        assert!(text.contains(&format!("<t:{}:F>", paid_at.timestamp())));
    }

    #[test]
    fn a_list_line_shows_player_name_rate_fee_and_status() {
        let line = payment_line(&bingo(), &participant(true, Some("Test Player"), false));

        assert_eq!(line, "<@42> · Test Player · clan member · 2M gp · Unpaid");
    }

    #[test]
    fn a_removed_player_is_marked_in_the_list() {
        let mut removed = participant(false, Some("Test Player"), true);
        removed.removed_at = Some(at("2026-12-10T00:00:00Z"));
        removed.removed_by = Some(99);

        let line = payment_line(&bingo(), &removed);

        assert!(line.ends_with(" · Removed"));
        assert!(
            !payment_line(&bingo(), &participant(false, Some("Test Player"), true))
                .contains("Removed")
        );
    }

    #[test]
    fn a_paid_line_shows_the_date_and_a_missing_name_is_explained() {
        let line = payment_line(&bingo(), &participant(false, None, true));

        assert!(line.contains("no name linked"));
        assert!(line.contains("guest"));
        assert!(line.contains("5M gp"));
        assert!(line.contains(&format!(
            "Paid <t:{}:d>",
            at("2026-12-04T00:00:00Z").timestamp()
        )));
    }
}
