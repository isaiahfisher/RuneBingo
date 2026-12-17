use poise::serenity_prelude as serenity;
use serenity::{CreateEmbed, CreateEmbedFooter};

use crate::commands::bingo::{autocomplete_bingo_name, find_bingo_or_reply};
use crate::commands::pagination::{PageView, page_count, paged_reply};
use crate::commands::payment::reply_private;
use crate::commands::signup::{NameCheck, check_name};
use crate::db::bingos::Bingo;
use crate::db::participants;
use crate::db::relinks::{self, ApproveOutcome, PendingRelink};
use crate::state::{Context, Error};

const REQUESTS_PER_PAGE: i64 = 10;

/// Review requests to change a linked RuneScape name.
///
/// Requires Manage Server or a role named `bingo_admin`. The check is on this group, and poise
/// runs it for every subcommand.
#[poise::command(
    slash_command,
    guild_only,
    check = "crate::commands::access::bingo_admin",
    subcommands("list", "approve", "deny"),
    subcommand_required
)]
pub async fn relink(_ctx: Context<'_>) -> Result<(), Error> {
    Ok(())
}

/// One line of `/bingo relink list`.
fn request_line(request: &PendingRelink) -> String {
    format!(
        "<@{}> · {} → **{}** · requested <t:{}:R>",
        request.discord_id,
        request
            .previous_name
            .as_deref()
            .map_or("(no name)".to_string(), |name| format!("**{name}**")),
        request.requested_name,
        request.requested_at.timestamp()
    )
}

/// The reply to `/bingo relink approve`, or the reason it could not be done.
fn approve_message(bingo: &Bingo, request: &PendingRelink, outcome: &ApproveOutcome) -> String {
    let who = format!("<@{}>", request.discord_id);
    match outcome {
        ApproveOutcome::Approved => format!(
            "Approved. {who} is now **{}** in **{}**. Let them know, as they are not notified.",
            request.requested_name, bingo.name
        ),
        ApproveOutcome::NameTaken => format!(
            "Another player in **{}** has linked **{}** since the request was made, so nothing was changed. Deny the request with `/bingo relink deny`.",
            bingo.name, request.requested_name
        ),
        ApproveOutcome::NotPending => {
            format!(
                "{who} has no open relink request in **{}** any more.",
                bingo.name
            )
        }
    }
}

/// Looks up a player's open request in a bingo, or tells the admin there is none.
///
/// Returns `None` after sending that message when the player has not joined, was removed, or has
/// nothing waiting.
async fn find_open_request(
    ctx: Context<'_>,
    bingo: &Bingo,
    player: &serenity::User,
) -> Result<Option<PendingRelink>, Error> {
    let pool = &ctx.data().db;
    let player_id = i64::try_from(player.id.get())?;

    let participant = participants::find(pool, bingo.id, player_id).await?;
    if participant.as_ref().is_none_or(|p| p.is_removed()) {
        reply_private(
            ctx,
            format!(
                "<@{player_id}> is not an active player in **{}**.",
                bingo.name
            ),
        )
        .await?;
        return Ok(None);
    }

    let request = relinks::find_pending(pool, bingo.id, player_id).await?;
    if request.is_none() {
        reply_private(
            ctx,
            format!(
                "<@{player_id}> has no open relink request in **{}**.",
                bingo.name
            ),
        )
        .await?;
    }
    Ok(request)
}

/// Lists the relink requests waiting for a decision, oldest first. The reply is private.
#[poise::command(slash_command, guild_only)]
pub async fn list(
    ctx: Context<'_>,
    #[description = "The bingo"]
    #[autocomplete = "autocomplete_bingo_name"]
    bingo: String,
) -> Result<(), Error> {
    let Some(bingo) = find_bingo_or_reply(ctx, &bingo).await? else {
        return Ok(());
    };
    let pool = &ctx.data().db;

    if relinks::count_pending(pool, bingo.id).await? == 0 {
        return reply_private(
            ctx,
            format!("**{}** has no relink requests waiting.", bingo.name),
        )
        .await;
    }

    let bingo = &bingo;
    paged_reply(ctx, move |page| async move {
        let total = relinks::count_pending(pool, bingo.id).await?;
        let total_pages = page_count(total, REQUESTS_PER_PAGE);
        let requests =
            relinks::list_pending(pool, bingo.id, REQUESTS_PER_PAGE, page * REQUESTS_PER_PAGE)
                .await?;

        let lines = requests
            .iter()
            .map(request_line)
            .collect::<Vec<_>>()
            .join("\n");
        let embed = CreateEmbed::new()
            .title(format!("Relink requests: {}", bingo.name))
            .description(lines)
            .footer(CreateEmbedFooter::new(format!(
                "Page {} of {total_pages} · {total} waiting",
                page + 1
            )));
        Ok(PageView { embed, total_pages })
    })
    .await
}

/// Approves a player's request to change their linked name.
///
/// The new name is checked with the RuneScape API again first, since it may have changed since
/// the request. If the player cannot be found or the API does not answer, nothing changes and the
/// request stays open. The player is not notified. The reply is private.
#[poise::command(slash_command, guild_only)]
pub async fn approve(
    ctx: Context<'_>,
    #[description = "The bingo"]
    #[autocomplete = "autocomplete_bingo_name"]
    bingo: String,
    #[description = "The player whose request to approve"] player: serenity::User,
) -> Result<(), Error> {
    ctx.defer_ephemeral().await?;
    let Some(bingo) = find_bingo_or_reply(ctx, &bingo).await? else {
        return Ok(());
    };
    let Some(request) = find_open_request(ctx, &bingo, &player).await? else {
        return Ok(());
    };
    let data = ctx.data();

    match check_name(&data.runescape, &request.requested_name).await {
        NameCheck::Found => {}
        NameCheck::NotFound => {
            return reply_private(
                ctx,
                format!(
                    "I could not find a RuneScape player named **{}** with a visible Event Log any more, so nothing was changed. Deny the request if the player cannot fix it.",
                    request.requested_name
                ),
            )
            .await;
        }
        NameCheck::Unavailable => {
            return reply_private(
                ctx,
                "The RuneScape API did not answer, so nothing was changed. Try again in a few minutes."
                    .to_string(),
            )
            .await;
        }
    }

    let admin_id = i64::try_from(ctx.author().id.get())?;
    let outcome = relinks::approve(&data.db, request.id, admin_id).await?;
    reply_private(ctx, approve_message(&bingo, &request, &outcome)).await
}

/// Denies a player's request to change their linked name. The reply is private.
///
/// Their current name stays linked and they can ask again. The player is not notified.
#[poise::command(slash_command, guild_only)]
pub async fn deny(
    ctx: Context<'_>,
    #[description = "The bingo"]
    #[autocomplete = "autocomplete_bingo_name"]
    bingo: String,
    #[description = "The player whose request to deny"] player: serenity::User,
) -> Result<(), Error> {
    let Some(bingo) = find_bingo_or_reply(ctx, &bingo).await? else {
        return Ok(());
    };
    let Some(request) = find_open_request(ctx, &bingo, &player).await? else {
        return Ok(());
    };

    let admin_id = i64::try_from(ctx.author().id.get())?;
    let text = if relinks::deny(&ctx.data().db, request.id, admin_id).await? {
        format!(
            "Denied. <@{}> stays linked as {} in **{}**. Let them know, as they are not notified.",
            request.discord_id,
            request
                .previous_name
                .as_deref()
                .map_or("(no name)".to_string(), |name| format!("**{name}**")),
            bingo.name
        )
    } else {
        format!(
            "<@{}> has no open relink request in **{}** any more.",
            request.discord_id, bingo.name
        )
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

    fn request() -> PendingRelink {
        PendingRelink {
            id: 5,
            participant_id: 1,
            discord_id: 42,
            previous_name: Some("Example".to_string()),
            requested_name: "Test Player".to_string(),
            requested_at: at("2026-12-10T00:00:00Z"),
        }
    }

    #[test]
    fn a_list_line_shows_the_player_both_names_and_when() {
        let line = request_line(&request());

        assert!(line.starts_with("<@42> · **Example** → **Test Player**"));
        assert!(line.contains("<t:"));
    }

    #[test]
    fn a_list_line_copes_with_no_previous_name() {
        let mut open = request();
        open.previous_name = None;

        assert!(request_line(&open).contains("(no name)"));
    }

    #[test]
    fn approving_says_who_has_which_name_and_that_nobody_was_told() {
        let text = approve_message(&bingo(), &request(), &ApproveOutcome::Approved);

        assert!(text.contains("<@42> is now **Test Player** in **Winter**"));
        assert!(text.contains("not notified"));
    }

    #[test]
    fn approving_a_name_that_was_taken_points_to_deny() {
        let text = approve_message(&bingo(), &request(), &ApproveOutcome::NameTaken);

        assert!(text.contains("nothing was changed"));
        assert!(text.contains("/bingo relink deny"));
    }

    #[test]
    fn approving_a_closed_request_says_so() {
        let text = approve_message(&bingo(), &request(), &ApproveOutcome::NotPending);

        assert!(text.contains("no open relink request"));
    }
}
