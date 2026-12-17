mod messages;

use chrono::Utc;

use crate::commands::common::{
    author_id, autocomplete_bingo_name, find_bingo_or_reply, reply_private,
};
use crate::commands::signup::messages::{
    Message, fee_note, join_message, link_message, payment_status, relink_message, removed_notice,
};
use crate::db::bingos::Bingo;
use crate::db::participants::{self, JoinOutcome};
use crate::db::status::Status;
use crate::runescape::names::clean_display_name;
use crate::services::linking::{LinkResult, attach_name, request_relink};
use crate::state::{Context, Error};

/// The name `/bingo join` will try, and where it came from.
#[derive(Debug, PartialEq, Eq)]
enum Candidate {
    Typed(String),
    FromServerName(String),
    Invalid(String),
    Nothing,
}

/// Chooses the name `/bingo join` tries: the typed one, or else the user's server name.
///
/// A typed name that cannot be a RuneScape name is reported back as [`Candidate::Invalid`]
/// and is never replaced by a guess. A server name that cannot be one is silently dropped,
/// since the user never offered it as a RuneScape name.
fn pick_candidate(typed: Option<&str>, server_name: &str) -> Candidate {
    match typed {
        Some(typed) => match clean_display_name(typed) {
            Ok(name) => Candidate::Typed(name),
            Err(reason) => Candidate::Invalid(reason),
        },
        None => match clean_display_name(server_name) {
            Ok(name) => Candidate::FromServerName(name),
            Err(_) => Candidate::Nothing,
        },
    }
}

/// The name the user goes by on this server: their nickname, else their display name.
async fn server_name_of(ctx: Context<'_>) -> String {
    match ctx.author_member().await {
        Some(member) => member.display_name().to_string(),
        None => ctx.author().display_name().to_string(),
    }
}

/// Sends a private embed reply.
async fn reply_message(ctx: Context<'_>, message: Message) -> Result<(), Error> {
    ctx.send(
        poise::CreateReply::default()
            .embed(message.into_embed())
            .ephemeral(true),
    )
    .await?;
    Ok(())
}

/// Looks up a bingo on this server that can still be joined or linked, or tells the user why not.
///
/// Returns `None` after sending the explanation when the bingo does not exist or has ended.
async fn open_bingo(ctx: Context<'_>, name: &str) -> Result<Option<Bingo>, Error> {
    let Some(bingo) = find_bingo_or_reply(ctx, name).await? else {
        return Ok(None);
    };

    if bingo.status_at(Utc::now()) == Status::Ended {
        reply_private(ctx, format!("**{}** has already ended.", bingo.name)).await?;
        return Ok(None);
    }

    Ok(Some(bingo))
}

/// Signs you up to a bingo, linking your RuneScape name if it can be found.
///
/// Give your RuneScape name as `rsn`, or leave it out and your server name is tried instead. The
/// name is looked up with the RuneScape API, and is linked only if that player exists and has a
/// visible Event Log. If it cannot be linked you are still signed up, and the reply tells you to
/// run `/bingo link`. Drops are only counted from the moment you join. If the bingo has an entry
/// fee, the reply states yours, which depends on `clan_member`.
#[poise::command(slash_command, guild_only)]
pub async fn join(
    ctx: Context<'_>,
    #[description = "The bingo to join"]
    #[autocomplete = "autocomplete_bingo_name"]
    bingo: String,
    #[description = "Your RuneScape name. Leave out to use your server name"] rsn: Option<String>,
    #[description = "Whether you are in the clan, which sets your entry fee. Defaults to no"]
    clan_member: Option<bool>,
) -> Result<(), Error> {
    ctx.defer_ephemeral().await?;
    let Some(bingo) = open_bingo(ctx, &bingo).await? else {
        return Ok(());
    };

    let data = ctx.data();
    let discord_id = author_id(ctx)?;

    let is_clan_member = clan_member.unwrap_or(false);
    let participant = match participants::join(&data.db, bingo.id, discord_id, is_clan_member)
        .await?
    {
        JoinOutcome::AlreadyJoined(existing) if existing.is_removed() => {
            return reply_private(ctx, removed_notice(&bingo.name)).await;
        }
        JoinOutcome::AlreadyJoined(existing) => {
            let mut text = match &existing.runescape_name {
                Some(name) => format!(
                    "You have already joined **{}** as **{name}**. To ask for a name change, use `/bingo link`.",
                    bingo.name
                ),
                None => format!(
                    "You have already joined **{}**, but no RuneScape name is linked yet. Use `/bingo link` to add one.",
                    bingo.name
                ),
            };
            if let Some(status) = payment_status(&bingo, &existing) {
                text.push_str("\n\n");
                text.push_str(&status);
            }
            return reply_private(ctx, text).await;
        }
        JoinOutcome::Joined(participant) => participant,
    };

    let (result, guessed) = match pick_candidate(rsn.as_deref(), &server_name_of(ctx).await) {
        Candidate::Typed(name) => (
            attach_name(&data.db, &data.runescape, participant.id, name).await?,
            false,
        ),
        Candidate::FromServerName(name) => (
            attach_name(&data.db, &data.runescape, participant.id, name).await?,
            true,
        ),
        Candidate::Invalid(reason) => (
            LinkResult::NoUsableName {
                reason: Some(reason),
            },
            false,
        ),
        Candidate::Nothing => (LinkResult::NoUsableName { reason: None }, true),
    };

    let message = join_message(&bingo.name, &result, guessed)
        .with_note(fee_note(&bingo, participant.is_clan_member));
    reply_message(ctx, message).await
}

/// Links your RuneScape name to your sign-up for a bingo.
///
/// The name is looked up with the RuneScape API, and is linked only if that player exists and
/// has a visible Event Log. A name that fails the check is never stored. If a name is already
/// linked, this files a request to change it instead, and the current name stays linked until a
/// bingo admin approves. You need to have joined the bingo first.
#[poise::command(slash_command, guild_only)]
pub async fn link(
    ctx: Context<'_>,
    #[description = "The bingo you joined"]
    #[autocomplete = "autocomplete_bingo_name"]
    bingo: String,
    #[description = "Your exact RuneScape name"] name: String,
) -> Result<(), Error> {
    ctx.defer_ephemeral().await?;
    let Some(bingo) = open_bingo(ctx, &bingo).await? else {
        return Ok(());
    };

    let data = ctx.data();
    let discord_id = author_id(ctx)?;

    let Some(participant) = participants::find(&data.db, bingo.id, discord_id).await? else {
        return reply_private(
            ctx,
            format!(
                "You have not joined **{}** yet. Use `/bingo join` first.",
                bingo.name
            ),
        )
        .await;
    };

    if participant.is_removed() {
        return reply_private(ctx, removed_notice(&bingo.name)).await;
    }

    let name = match clean_display_name(&name) {
        Ok(name) => name,
        Err(reason) => {
            let result = LinkResult::NoUsableName {
                reason: Some(reason),
            };
            return reply_message(ctx, link_message(&bingo.name, &result)).await;
        }
    };

    let message = match &participant.runescape_name {
        Some(current) => {
            let result =
                request_relink(&data.db, &data.runescape, &participant, current, name).await?;
            relink_message(&bingo.name, &result)
        }
        None => {
            let result = attach_name(&data.db, &data.runescape, participant.id, name).await?;
            link_message(&bingo.name, &result)
        }
    };
    reply_message(ctx, message).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_typed_name_wins_over_the_server_name() {
        assert_eq!(
            pick_candidate(Some("test_player"), "Server Nick"),
            Candidate::Typed("test player".to_string())
        );
    }

    #[test]
    fn without_a_typed_name_the_server_name_is_tried() {
        assert_eq!(
            pick_candidate(None, " Server  Nick "),
            Candidate::FromServerName("Server Nick".to_string())
        );
    }

    #[test]
    fn a_bad_typed_name_is_reported_and_never_replaced_by_the_server_name() {
        let candidate = pick_candidate(Some("Not!Valid"), "Server Nick");
        assert!(matches!(candidate, Candidate::Invalid(reason) if reason.contains('!')));
    }

    #[test]
    fn an_unusable_server_name_gives_nothing_to_try() {
        assert_eq!(
            pick_candidate(None, "A very long server nickname"),
            Candidate::Nothing
        );
        assert_eq!(pick_candidate(None, "Player 😀"), Candidate::Nothing);
    }
}
