use poise::serenity_prelude as serenity;
use serenity::{
    AutocompleteChoice, ComponentInteraction, CreateAutocompleteResponse, CreateEmbed,
    EditInteractionResponse, ModalInteraction,
};

use crate::db::bingos::{self, Bingo};
use crate::db::item_sets;
use crate::db::items;
use crate::db::participants::{self, Participant};
use crate::state::{Context, Error};

const AUTOCOMPLETE_LIMIT: i64 = 25;

/// Converts a Discord id, such as a user or guild id, to the signed integer the database stores.
///
/// # Errors
/// Returns an error if the id does not fit in an `i64`, which real Discord ids never do.
pub(crate) fn db_id(id: impl Into<u64>) -> Result<i64, Error> {
    Ok(i64::try_from(id.into())?)
}

/// The database id of the person who ran the command.
pub(crate) fn author_id(ctx: Context<'_>) -> Result<i64, Error> {
    db_id(ctx.author().id)
}

/// The guild the command ran in, as the signed integer the database stores.
pub(crate) fn guild_id_of(ctx: Context<'_>) -> Result<i64, Error> {
    let guild_id = ctx
        .guild_id()
        .ok_or_else(|| anyhow::anyhow!("command ran outside a guild"))?;
    db_id(guild_id)
}

/// A count with its noun in the right form, like `1 drop` or `5 drops`.
///
/// Only regular plurals that add an `s` are supported.
pub(crate) fn plural(count: i64, noun: &str) -> String {
    if count == 1 {
        format!("{count} {noun}")
    } else {
        format!("{count} {noun}s")
    }
}

/// Sends a reply that only the person who ran the command can see.
pub(crate) async fn reply_private(ctx: Context<'_>, text: impl Into<String>) -> Result<(), Error> {
    ctx.send(poise::CreateReply::default().content(text).ephemeral(true))
        .await?;
    Ok(())
}

/// Finds a bingo on this server by name, or tells the user privately that there is none.
///
/// Returns `None` after sending that message when no bingo has the name.
pub(crate) async fn find_bingo_or_reply(
    ctx: Context<'_>,
    name: &str,
) -> Result<Option<Bingo>, Error> {
    let guild_id = guild_id_of(ctx)?;

    match bingos::find_by_name(&ctx.data().db, guild_id, name).await? {
        Some(bingo) => Ok(Some(bingo)),
        None => {
            reply_private(
                ctx,
                format!("This server has no bingo named **{}**.", name.trim()),
            )
            .await?;
            Ok(None)
        }
    }
}

/// Finds a user's sign-up for a bingo, removed or not, or tells the admin privately that they
/// have not joined.
///
/// Returns `None` after sending that message when the user has no sign-up.
pub(crate) async fn find_participant_or_reply(
    ctx: Context<'_>,
    bingo: &Bingo,
    user: &serenity::User,
) -> Result<Option<Participant>, Error> {
    let discord_id = db_id(user.id)?;
    let participant = participants::find(&ctx.data().db, bingo.id, discord_id).await?;
    if participant.is_none() {
        reply_private(
            ctx,
            format!("<@{discord_id}> has not joined **{}**.", bingo.name),
        )
        .await?;
    }
    Ok(participant)
}

/// Like [`find_participant_or_reply`], but also refuses a user an admin removed, pointing to
/// `/bingo restore`.
pub(crate) async fn find_active_participant_or_reply(
    ctx: Context<'_>,
    bingo: &Bingo,
    user: &serenity::User,
) -> Result<Option<Participant>, Error> {
    let Some(participant) = find_participant_or_reply(ctx, bingo, user).await? else {
        return Ok(None);
    };
    if participant.is_removed() {
        reply_private(
            ctx,
            format!(
                "<@{}> was removed from **{}**. Restore them with `/bingo restore` first.",
                participant.discord_id, bingo.name
            ),
        )
        .await?;
        return Ok(None);
    }
    Ok(Some(participant))
}

/// Suggests the names of this server's bingos that contain what the user has typed so far.
///
/// A failure is logged and gives no suggestions, since a broken suggestion list should not stop
/// the person from typing a name.
pub(crate) async fn autocomplete_bingo_name(
    ctx: Context<'_>,
    partial: &str,
) -> CreateAutocompleteResponse {
    let Ok(guild_id) = guild_id_of(ctx) else {
        return CreateAutocompleteResponse::new();
    };

    let names =
        match bingos::names_matching(&ctx.data().db, guild_id, partial, AUTOCOMPLETE_LIMIT).await {
            Ok(names) => names,
            Err(error) => {
                tracing::warn!(%error, "bingo name autocomplete failed");
                Vec::new()
            }
        };

    CreateAutocompleteResponse::new()
        .set_choices(names.into_iter().map(AutocompleteChoice::from).collect())
}

/// Builds an autocomplete response from names, logging a failed lookup instead of hiding it.
///
/// `what` says what was being suggested, for the log line.
pub(crate) fn suggestions(
    what: &str,
    names: anyhow::Result<Vec<String>>,
) -> CreateAutocompleteResponse {
    let names = names.unwrap_or_else(|error| {
        tracing::warn!(%error, "{what} autocomplete failed");
        Vec::new()
    });
    CreateAutocompleteResponse::new()
        .set_choices(names.into_iter().map(AutocompleteChoice::from).collect())
}

/// Suggests item names that contain what has been typed.
pub(crate) async fn autocomplete_item_name(
    ctx: Context<'_>,
    partial: &str,
) -> CreateAutocompleteResponse {
    let found = items::search(&ctx.data().db, partial, AUTOCOMPLETE_LIMIT, 0)
        .await
        .map(|found| found.into_iter().map(|item| item.name).collect());
    suggestions("item", found)
}

/// Suggests item set names that contain what has been typed.
pub(crate) async fn autocomplete_set_name(
    ctx: Context<'_>,
    partial: &str,
) -> CreateAutocompleteResponse {
    let found = item_sets::list(&ctx.data().db, partial, AUTOCOMPLETE_LIMIT, 0)
        .await
        .map(|found| found.into_iter().map(|set| set.name).collect());
    suggestions("item set", found)
}

/// Shortens a name to fit Discord's 100 character limit for menu labels.
pub(crate) fn truncate_label(name: &str) -> String {
    name.chars().take(100).collect()
}

/// The latest interaction a user triggered in a running message.
///
/// Its token stays valid for 15 minutes from that moment, unlike the token of the original
/// command, so it can still edit the message long after the command was run.
#[derive(Clone)]
pub(crate) enum Responder {
    Component(Box<ComponentInteraction>),
    Modal(Box<ModalInteraction>),
}

/// Replaces a message's content with a closing embed and removes its controls.
///
/// Tries the latest interaction first, since the original command's token expires 15 minutes
/// after the command was run, then the original reply. A failure is logged and swallowed, because
/// the message is only being tidied up and there is nobody left to tell.
pub(crate) async fn close_message(
    ctx: Context<'_>,
    reply: &poise::ReplyHandle<'_>,
    last: Option<&Responder>,
    embed: CreateEmbed,
) {
    let edit = || {
        EditInteractionResponse::new()
            .embed(embed.clone())
            .components(Vec::new())
    };
    let edited = match last {
        Some(Responder::Component(interaction)) => interaction.edit_response(ctx, edit()).await,
        Some(Responder::Modal(interaction)) => interaction.edit_response(ctx, edit()).await,
        None => Err(serenity::Error::Other("no interaction to edit through")),
    };
    if edited.is_ok() {
        return;
    }
    let fallback = poise::CreateReply::default()
        .embed(embed)
        .components(Vec::new());
    if let Err(error) = reply.edit(ctx, fallback).await {
        tracing::warn!(%error, "could not close a finished message");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_convert_and_an_oversized_one_is_an_error() {
        assert_eq!(db_id(42u64).unwrap(), 42);
        assert!(db_id(u64::MAX).is_err());
    }

    #[test]
    fn counts_get_the_right_noun_form() {
        assert_eq!(plural(0, "drop"), "0 drops");
        assert_eq!(plural(1, "drop"), "1 drop");
        assert_eq!(plural(12, "member"), "12 members");
    }

    #[test]
    fn long_labels_are_cut_to_discords_limit() {
        assert_eq!(truncate_label(&"x".repeat(150)).chars().count(), 100);
        assert_eq!(truncate_label("Short"), "Short");
    }
}
