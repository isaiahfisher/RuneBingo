use std::time::Duration;

use poise::serenity_prelude as serenity;
use serenity::{
    ButtonStyle, ComponentInteractionCollector, CreateActionRow, CreateButton,
    CreateInteractionResponse, CreateInteractionResponseMessage,
};

use crate::commands::bingo::{autocomplete_bingo_name, find_bingo_or_reply};
use crate::commands::money::format_gp;
use crate::db::bingos::Bingo;
use crate::db::drops;
use crate::db::participants::{self, Participant, RemoveOutcome, RestoreOutcome};
use crate::state::{Context, Error};

/// "1 drop" or "5 drops".
fn drops_phrase(count: i64) -> String {
    if count == 1 {
        "1 drop".to_string()
    } else {
        format!("{count} drops")
    }
}

/// The reply to `/bingo remove`.
///
/// `participant` is the sign-up as it was before this command ran, so its `removed_at` says
/// whether they had already been removed. `kept_drops` is how many recorded drops remain.
fn remove_message(
    bingo: &Bingo,
    participant: &Participant,
    outcome: RemoveOutcome,
    delete_drops: bool,
    kept_drops: i64,
) -> String {
    let who = format!("<@{}>", participant.discord_id);
    let mut text = match (outcome.newly_removed, delete_drops) {
        (true, false) => format!(
            "Removed {who} from **{}**. Their {} still count, but drops after this moment will not be counted.",
            bingo.name,
            drops_phrase(kept_drops)
        ),
        (true, true) => format!(
            "Removed {who} from **{}** and deleted their {}.",
            bingo.name,
            drops_phrase(outcome.drops_deleted as i64)
        ),
        (false, false) => format!(
            "{who} was already removed from **{}**{}. Nothing was changed. Set `delete_drops` to delete their {}.",
            bingo.name,
            participant
                .removed_at
                .map(|at| format!(" on <t:{}:F>", at.timestamp()))
                .unwrap_or_default(),
            drops_phrase(kept_drops)
        ),
        (false, true) => format!(
            "{who} was already removed from **{}**{}. Deleted their {}.",
            bingo.name,
            participant
                .removed_at
                .map(|at| format!(" on <t:{}:F>", at.timestamp()))
                .unwrap_or_default(),
            drops_phrase(outcome.drops_deleted as i64)
        ),
    };

    if participant.has_paid() {
        text.push_str(&format!(
            "\n\nThey were marked as paid ({}), and that stays recorded. If you refund them, use `/payment unverify` to clear it.",
            format_gp(bingo.fee_for(participant.is_clan_member))
        ));
    }
    text
}

const CONFIRM_ID: &str = "remove-confirm";
const CANCEL_ID: &str = "remove-cancel";
const CONFIRM_TIMEOUT: Duration = Duration::from_secs(120);

/// The warning shown before drops are deleted, naming how many will go.
fn confirm_text(who: &str, bingo_name: &str, drop_count: i64) -> String {
    format!(
        "Remove {who} from **{bingo_name}** and permanently delete their {}? This cannot be undone. Press **Delete and remove** to continue or **Cancel** to leave everything as it is.",
        drops_phrase(drop_count)
    )
}

/// The reply to `/bingo restore`.
///
/// `name_cleared` means someone else linked the player's RuneScape name while they were removed,
/// so they must link again.
fn restore_message(bingo: &Bingo, discord_id: i64, outcome: &RestoreOutcome) -> String {
    let who = format!("<@{discord_id}>");
    match outcome {
        RestoreOutcome::NotRemoved => {
            format!(
                "{who} is not removed from **{}**. Nothing was changed.",
                bingo.name
            )
        }
        RestoreOutcome::Restored { name_cleared } => {
            let mut text = format!(
                "Restored {who} to **{}**. Drops from now on count; drops made while they were removed do not. Their earlier drops and payment record were kept.",
                bingo.name
            );
            if *name_cleared {
                text.push_str(
                    "\n\nTheir RuneScape name was linked by someone else in the meantime, so it was unlinked. They need to run `/bingo link` again.",
                );
            }
            text
        }
    }
}

/// Reply with a private plain message.
async fn reply_private(ctx: Context<'_>, content: String) -> Result<(), Error> {
    ctx.send(
        poise::CreateReply::default()
            .content(content)
            .ephemeral(true),
    )
    .await?;
    Ok(())
}

/// Asks the admin to confirm deleting `drop_count` drops, and returns whether they agreed.
///
/// Edits the confirmation message to say what happened. Waiting for longer than two minutes
/// counts as cancelling.
async fn confirm_drop_deletion(
    ctx: Context<'_>,
    who: &str,
    bingo_name: &str,
    drop_count: i64,
) -> Result<bool, Error> {
    let buttons = || {
        vec![CreateActionRow::Buttons(vec![
            CreateButton::new(CONFIRM_ID)
                .label("Delete and remove")
                .style(ButtonStyle::Danger),
            CreateButton::new(CANCEL_ID).label("Cancel"),
        ])]
    };
    let handle = ctx
        .send(
            poise::CreateReply::default()
                .content(confirm_text(who, bingo_name, drop_count))
                .components(buttons())
                .ephemeral(true),
        )
        .await?;
    let message_id = handle.message().await?.id;

    let press = ComponentInteractionCollector::new(ctx)
        .message_id(message_id)
        .author_id(ctx.author().id)
        .timeout(CONFIRM_TIMEOUT)
        .await;

    let Some(press) = press else {
        handle
            .edit(
                ctx,
                poise::CreateReply::default()
                    .content("Timed out. Nobody was removed and nothing was deleted.")
                    .components(Vec::new()),
            )
            .await?;
        return Ok(false);
    };

    let confirmed = press.data.custom_id == CONFIRM_ID;
    let text = if confirmed {
        "Removing and deleting drops..."
    } else {
        "Cancelled. Nobody was removed and nothing was deleted."
    };
    press
        .create_response(
            ctx,
            CreateInteractionResponse::UpdateMessage(
                CreateInteractionResponseMessage::new()
                    .content(text)
                    .components(Vec::new()),
            ),
        )
        .await?;
    Ok(confirmed)
}

/// Removes a player from a bingo.
///
/// Their drops recorded so far still count, unless `delete_drops` is true, which deletes them
/// for good after a confirmation step (skipped when they have no drops). Either way, drops after
/// the removal are never counted and their activity is no longer checked. A removed player
/// cannot rejoin on their own and their RuneScape name becomes free for someone else, but an
/// admin can undo this with `/bingo restore`. A paid mark stays until you clear it. Works on a
/// bingo that has ended too. The reply is private.
#[poise::command(
    slash_command,
    guild_only,
    check = "crate::commands::access::bingo_admin"
)]
pub async fn remove(
    ctx: Context<'_>,
    #[description = "The bingo"]
    #[autocomplete = "autocomplete_bingo_name"]
    bingo: String,
    #[description = "The player to remove"] player: serenity::User,
    #[description = "Also delete their recorded drops, permanently. Defaults to no"]
    delete_drops: Option<bool>,
) -> Result<(), Error> {
    let Some(bingo) = find_bingo_or_reply(ctx, &bingo).await? else {
        return Ok(());
    };
    let pool = &ctx.data().db;
    let player_id = i64::try_from(player.id.get())?;
    let delete_drops = delete_drops.unwrap_or(false);

    let Some(participant) = participants::find(pool, bingo.id, player_id).await? else {
        return reply_private(
            ctx,
            format!("<@{player_id}> has not joined **{}**.", bingo.name),
        )
        .await;
    };

    let existing_drops = drops::count_for_participant(pool, participant.id).await?;
    let confirmed_already = !(delete_drops && existing_drops > 0);
    if !confirmed_already
        && !confirm_drop_deletion(ctx, &format!("<@{player_id}>"), &bingo.name, existing_drops)
            .await?
    {
        return Ok(());
    }

    let admin_id = i64::try_from(ctx.author().id.get())?;
    let outcome = participants::remove(pool, participant.id, admin_id, delete_drops).await?;
    let kept_drops = drops::count_for_participant(pool, participant.id).await?;
    let text = remove_message(&bingo, &participant, outcome, delete_drops, kept_drops);

    if confirmed_already {
        reply_private(ctx, text).await
    } else {
        ctx.send(poise::CreateReply::default().content(text).ephemeral(true))
            .await?;
        Ok(())
    }
}

/// Lets a removed player take part in a bingo again.
///
/// Counting restarts from the moment you run this: drops made while they were removed are not
/// counted, drops recorded before the removal are kept, and their payment record is untouched.
/// If someone else linked their RuneScape name in the meantime it is unlinked from them and they
/// must run `/bingo link`. The reply is private.
#[poise::command(
    slash_command,
    guild_only,
    check = "crate::commands::access::bingo_admin"
)]
pub async fn restore(
    ctx: Context<'_>,
    #[description = "The bingo"]
    #[autocomplete = "autocomplete_bingo_name"]
    bingo: String,
    #[description = "The player to restore"] player: serenity::User,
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

    let outcome = participants::restore(pool, participant.id).await?;
    reply_private(ctx, restore_message(&bingo, player_id, &outcome)).await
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

    fn participant(paid: bool, removed: bool) -> Participant {
        Participant {
            id: 1,
            bingo_id: 1,
            discord_id: 42,
            runescape_name: None,
            created_at: at("2026-12-03T00:00:00Z"),
            is_clan_member: false,
            paid_at: paid.then(|| at("2026-12-04T00:00:00Z")),
            paid_by: paid.then_some(99),
            removed_at: removed.then(|| at("2026-12-10T00:00:00Z")),
            removed_by: removed.then_some(99),
            rejoined_at: None,
        }
    }

    fn outcome(newly_removed: bool, drops_deleted: u64) -> RemoveOutcome {
        RemoveOutcome {
            newly_removed,
            drops_deleted,
        }
    }

    #[test]
    fn drops_are_counted_in_words() {
        assert_eq!(drops_phrase(0), "0 drops");
        assert_eq!(drops_phrase(1), "1 drop");
        assert_eq!(drops_phrase(12), "12 drops");
    }

    #[test]
    fn removing_and_keeping_drops_says_they_still_count() {
        let text = remove_message(
            &bingo(),
            &participant(false, false),
            outcome(true, 0),
            false,
            3,
        );

        assert!(text.contains("Removed <@42> from **Winter**"));
        assert!(text.contains("Their 3 drops still count"));
        assert!(text.contains("will not be counted"));
        assert!(!text.contains("deleted"));
    }

    #[test]
    fn removing_and_deleting_drops_reports_how_many_were_deleted() {
        let text = remove_message(
            &bingo(),
            &participant(false, false),
            outcome(true, 5),
            true,
            0,
        );

        assert!(text.contains("and deleted their 5 drops"));
        assert!(!text.contains("still count"));
    }

    #[test]
    fn removing_someone_already_removed_changes_nothing_and_offers_the_flag() {
        let previous = participant(false, true);

        let text = remove_message(&bingo(), &previous, outcome(false, 0), false, 2);

        assert!(text.contains("already removed"));
        assert!(text.contains(&format!("<t:{}:F>", at("2026-12-10T00:00:00Z").timestamp())));
        assert!(text.contains("Nothing was changed"));
        assert!(text.contains("`delete_drops`"));
    }

    #[test]
    fn deleting_drops_of_someone_already_removed_reports_the_deletion() {
        let text = remove_message(
            &bingo(),
            &participant(false, true),
            outcome(false, 2),
            true,
            0,
        );

        assert!(text.contains("already removed"));
        assert!(text.contains("Deleted their 2 drops"));
    }

    #[test]
    fn a_paid_player_gets_a_refund_reminder_with_their_fee() {
        let text = remove_message(
            &bingo(),
            &participant(true, false),
            outcome(true, 0),
            false,
            0,
        );

        assert!(text.contains("marked as paid (5,000,000 gp)"));
        assert!(text.contains("/payment unverify"));
    }

    #[test]
    fn an_unpaid_player_gets_no_refund_reminder() {
        let text = remove_message(
            &bingo(),
            &participant(false, false),
            outcome(true, 0),
            false,
            0,
        );

        assert!(!text.contains("refund"));
    }
    #[test]
    fn the_confirmation_names_the_player_bingo_and_drop_count() {
        let text = confirm_text("<@42>", "Winter", 7);

        assert!(text.contains("<@42>"));
        assert!(text.contains("**Winter**"));
        assert!(text.contains("7 drops"));
        assert!(text.contains("cannot be undone"));
    }

    #[test]
    fn restoring_says_what_counts_and_what_was_kept() {
        let text = restore_message(
            &bingo(),
            42,
            &RestoreOutcome::Restored {
                name_cleared: false,
            },
        );

        assert!(text.contains("Restored <@42> to **Winter**"));
        assert!(text.contains("from now on count"));
        assert!(!text.contains("/bingo link"));
    }

    #[test]
    fn restoring_tells_the_admin_when_the_name_was_unlinked() {
        let text = restore_message(
            &bingo(),
            42,
            &RestoreOutcome::Restored { name_cleared: true },
        );

        assert!(text.contains("/bingo link"));
    }

    #[test]
    fn restoring_someone_who_is_not_removed_changes_nothing() {
        let text = restore_message(&bingo(), 42, &RestoreOutcome::NotRemoved);

        assert!(text.contains("is not removed"));
        assert!(text.contains("Nothing was changed"));
    }
}
