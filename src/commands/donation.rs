use poise::serenity_prelude as serenity;
use serenity::{CreateEmbed, CreateEmbedFooter};

use crate::commands::bingo::{autocomplete_bingo_name, find_bingo_or_reply};
use crate::commands::money::{format_gp, parse_gp};
use crate::commands::pagination::{PageView, page_count, paged_reply};
use crate::commands::payment::reply_private;
use crate::db::bingos::Bingo;
use crate::db::donations::{self, Donation};
use crate::state::{Context, Error};

const DONATIONS_PER_PAGE: i64 = 10;

/// Reads a donation amount such as `5m` or `250k`, which must be more than zero.
fn parse_donation_amount(text: &str) -> Result<i64, String> {
    match parse_gp(text) {
        Ok(0) => Err("A donation must be more than 0 gp.".to_string()),
        Ok(amount) => Ok(amount),
        Err(message) => Err(format!("The amount: {message}")),
    }
}

/// Who gave a donation: a mention, or "Anonymous".
fn donor_label(donation: &Donation) -> String {
    match donation.donor_discord_id {
        Some(id) => format!("<@{id}>"),
        None => "Anonymous".to_string(),
    }
}

/// One line of `/payment donations`: the id to remove it by, the amount, the donor and the date.
fn donation_line(donation: &Donation) -> String {
    format!(
        "`#{}` · {} · {} · <t:{}:d> · recorded by <@{}>",
        donation.id,
        format_gp(donation.amount),
        donor_label(donation),
        donation.created_at.timestamp(),
        donation.recorded_by
    )
}

/// The reply to `/payment donation`.
fn donation_message(bingo: &Bingo, donation: &Donation) -> String {
    format!(
        "Recorded a donation of {} from {} to **{}**. Its id is `#{}`; use `/payment donation_remove` with it if this was a mistake.",
        format_gp(donation.amount),
        donor_label(donation),
        bingo.name,
        donation.id
    )
}

/// Records a donation to a bingo, on top of entry fees.
///
/// The amount accepts abbreviations such as `5m` and `250k`. Leave `donor` out for an anonymous
/// donation; the donor does not have to have joined the bingo. Donations count towards the total
/// in `/bingo info` and never affect anyone's paid status. Works on a bingo that has ended too.
/// The reply is private.
#[poise::command(slash_command, guild_only)]
pub async fn donation(
    ctx: Context<'_>,
    #[description = "The bingo"]
    #[autocomplete = "autocomplete_bingo_name"]
    bingo: String,
    #[description = "Amount of gold, such as 5m or 250k"] amount: String,
    #[description = "Who donated. Leave out for an anonymous donation"] donor: Option<
        serenity::User,
    >,
) -> Result<(), Error> {
    let Some(bingo) = find_bingo_or_reply(ctx, &bingo).await? else {
        return Ok(());
    };
    let amount = match parse_donation_amount(&amount) {
        Ok(amount) => amount,
        Err(message) => return reply_private(ctx, message).await,
    };
    let donor_id = donor.map(|user| i64::try_from(user.id.get())).transpose()?;
    let admin_id = i64::try_from(ctx.author().id.get())?;

    let donation = donations::add(&ctx.data().db, bingo.id, donor_id, amount, admin_id).await?;
    reply_private(ctx, donation_message(&bingo, &donation)).await
}

/// Lists a bingo's donations, newest first.
///
/// Each line shows the id it can be removed by with `/payment donation_remove`. The reply is
/// private.
#[poise::command(slash_command, guild_only)]
pub async fn donations(
    ctx: Context<'_>,
    #[description = "The bingo"]
    #[autocomplete = "autocomplete_bingo_name"]
    bingo: String,
) -> Result<(), Error> {
    let Some(bingo) = find_bingo_or_reply(ctx, &bingo).await? else {
        return Ok(());
    };
    let pool = &ctx.data().db;

    if donations::count_for_bingo(pool, bingo.id).await? == 0 {
        return reply_private(ctx, format!("**{}** has no donations yet.", bingo.name)).await;
    }

    let bingo = &bingo;
    paged_reply(ctx, move |page| async move {
        let total = donations::count_for_bingo(pool, bingo.id).await?;
        let total_pages = page_count(total, DONATIONS_PER_PAGE);
        let rows = donations::list_for_bingo(
            pool,
            bingo.id,
            DONATIONS_PER_PAGE,
            page * DONATIONS_PER_PAGE,
        )
        .await?;

        let lines = rows
            .iter()
            .map(donation_line)
            .collect::<Vec<_>>()
            .join("\n");
        let embed = CreateEmbed::new()
            .title(format!("Donations: {}", bingo.name))
            .description(lines)
            .footer(CreateEmbedFooter::new(format!(
                "Page {} of {total_pages} · {total} donations",
                page + 1
            )));
        Ok(PageView { embed, total_pages })
    })
    .await
}

/// Deletes a donation that was entered by mistake.
///
/// Get the id from `/payment donations`. The reply is private.
#[poise::command(slash_command, guild_only)]
pub async fn donation_remove(
    ctx: Context<'_>,
    #[description = "The bingo"]
    #[autocomplete = "autocomplete_bingo_name"]
    bingo: String,
    #[description = "The donation id, shown by /payment donations"]
    #[min = 1]
    id: i64,
) -> Result<(), Error> {
    let Some(bingo) = find_bingo_or_reply(ctx, &bingo).await? else {
        return Ok(());
    };

    let text = match donations::remove(&ctx.data().db, bingo.id, id).await? {
        Some(removed) => format!(
            "Deleted donation `#{}` of {} from {} in **{}**.",
            removed.id,
            format_gp(removed.amount),
            donor_label(&removed),
            bingo.name
        ),
        None => format!("**{}** has no donation `#{id}`.", bingo.name),
    };
    reply_private(ctx, text).await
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
            member_fee: 0,
            guest_fee: 0,
        }
    }

    fn donation(donor: Option<i64>) -> Donation {
        Donation {
            id: 7,
            bingo_id: 1,
            donor_discord_id: donor,
            amount: 5_000_000,
            recorded_by: 99,
            created_at: at("2026-12-10T00:00:00Z"),
        }
    }

    #[test]
    fn amounts_accept_abbreviations() {
        assert_eq!(parse_donation_amount("5m"), Ok(5_000_000));
        assert_eq!(parse_donation_amount("250K"), Ok(250_000));
    }

    #[test]
    fn a_zero_amount_is_refused() {
        assert_eq!(
            parse_donation_amount("0"),
            Err("A donation must be more than 0 gp.".to_string())
        );
    }

    #[test]
    fn an_unreadable_amount_says_which_field_was_wrong() {
        let message = parse_donation_amount("lots").unwrap_err();

        assert!(message.starts_with("The amount: "));
    }

    #[test]
    fn a_named_donor_is_mentioned_and_a_missing_one_is_anonymous() {
        assert_eq!(donor_label(&donation(Some(42))), "<@42>");
        assert_eq!(donor_label(&donation(None)), "Anonymous");
    }

    #[test]
    fn the_confirmation_gives_amount_donor_bingo_and_the_id_to_remove_it_by() {
        let text = donation_message(&bingo(), &donation(Some(42)));

        assert!(text.contains("5,000,000 gp"));
        assert!(text.contains("<@42>"));
        assert!(text.contains("**Winter**"));
        assert!(text.contains("`#7`"));
    }

    #[test]
    fn a_list_line_shows_id_amount_donor_and_recorder() {
        let line = donation_line(&donation(None));

        assert!(line.starts_with("`#7` · 5,000,000 gp · Anonymous"));
        assert!(line.contains("<@99>"));
    }
}
