use anyhow::Result;
use chrono::Utc;
use poise::serenity_prelude as serenity;
use serenity::{Colour, CreateEmbed};

use crate::commands::bingo::{autocomplete_bingo_name, guild_id_of};
use crate::db::bingos::{self, Bingo};
use crate::db::participants::{self, JoinOutcome, LinkOutcome};
use crate::db::status::Status;
use crate::runescape::RunescapeClient;
use crate::runescape::names::clean_display_name;
use crate::state::{Context, Data, Error};

/// What the RuneScape API says about a name.
enum NameCheck {
    Found,
    NotFound,
    Unavailable,
}

/// What came of trying to attach a RuneScape name to a sign-up.
#[derive(Debug, PartialEq, Eq)]
enum LinkResult {
    Linked { name: String },
    NameTaken { name: String },
    NotFound { name: String },
    Unavailable { name: String },
    NoUsableName { reason: Option<String> },
}

/// The name `/bingo join` will try, and where it came from.
#[derive(Debug, PartialEq, Eq)]
enum Candidate {
    Typed(String),
    FromServerName(String),
    Invalid(String),
    Nothing,
}

/// A reply ready to be shown: a title, a body, and whether it is good news.
#[derive(Debug, PartialEq, Eq)]
struct Message {
    title: String,
    body: String,
    good: bool,
}

impl Message {
    fn new(good: bool, title: &str, body: String) -> Self {
        Self {
            title: title.to_string(),
            body,
            good,
        }
    }

    /// Green for good news and orange for a warning the user needs to act on.
    fn into_embed(self) -> CreateEmbed {
        CreateEmbed::new()
            .title(self.title)
            .description(self.body)
            .colour(if self.good {
                Colour::DARK_GREEN
            } else {
                Colour::ORANGE
            })
    }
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

/// The steps a user can take when a name did not link.
fn link_instructions(bingo_name: &str) -> String {
    format!(
        "**Next step:** run `/bingo link` with `bingo` set to **{bingo_name}** and `name` set to your exact RuneScape name.\n\n\
         If you are sure of the spelling, check that your Event Log is visible in your RuneMetrics settings. \
         The bot can only read the Event Log of public profiles."
    )
}

/// The reply to `/bingo join` for a new sign-up.
fn join_message(bingo_name: &str, result: &LinkResult, guessed: bool) -> Message {
    let how = if guessed {
        " I used your server name. If that is not your RuneScape name, run `/bingo link`."
    } else {
        ""
    };

    match result {
        LinkResult::Linked { name } => Message::new(
            true,
            "You're in!",
            format!("You joined **{bingo_name}** as **{name}**.{how}"),
        ),
        LinkResult::NotFound { name } => Message::new(
            false,
            "Joined, but your name is not linked",
            format!(
                "You are signed up for **{bingo_name}**, but I could not find a RuneScape player named **{name}** with a visible Event Log.{} \
                 Drops will not count until a name is linked.\n\n{}",
                if guessed {
                    " That was your server name."
                } else {
                    ""
                },
                link_instructions(bingo_name)
            ),
        ),
        LinkResult::NameTaken { name } => Message::new(
            false,
            "Joined, but that name is already used",
            format!(
                "You are signed up for **{bingo_name}**, but another player in this bingo has already linked **{name}**. \
                 If that is really your account, tell a server admin. Drops will not count until a name is linked.\n\n{}",
                link_instructions(bingo_name)
            ),
        ),
        LinkResult::Unavailable { name } => Message::new(
            false,
            "Joined, but I could not check your name",
            format!(
                "You are signed up for **{bingo_name}**, but the RuneScape API did not answer when I looked up **{name}**. \
                 Nothing was linked, so drops will not count until a name is linked. Try `/bingo link` again in a few minutes.\n\n{}",
                link_instructions(bingo_name)
            ),
        ),
        LinkResult::NoUsableName { reason } => Message::new(
            false,
            "Joined, but your name is not linked",
            format!(
                "You are signed up for **{bingo_name}**. {} Drops will not count until a name is linked.\n\n{}",
                reason
                    .as_deref()
                    .unwrap_or("Your server name cannot be used as a RuneScape name."),
                link_instructions(bingo_name)
            ),
        ),
    }
}

/// The reply to `/bingo link`.
fn link_message(bingo_name: &str, result: &LinkResult) -> Message {
    match result {
        LinkResult::Linked { name } => Message::new(
            true,
            "Name linked",
            format!("**{name}** is now linked to your sign-up for **{bingo_name}**."),
        ),
        LinkResult::NotFound { name } => Message::new(
            false,
            "Name not linked",
            format!(
                "I could not find a RuneScape player named **{name}** with a visible Event Log, so nothing was changed. \
                 Check the spelling, and that your Event Log is visible in your RuneMetrics settings, then run `/bingo link` again."
            ),
        ),
        LinkResult::NameTaken { name } => Message::new(
            false,
            "Name not linked",
            format!(
                "Another player in **{bingo_name}** has already linked **{name}**, so nothing was changed. \
                 If that is really your account, tell a server admin."
            ),
        ),
        LinkResult::Unavailable { name } => Message::new(
            false,
            "Name not linked",
            format!(
                "The RuneScape API did not answer when I looked up **{name}**, so nothing was changed. Try again in a few minutes."
            ),
        ),
        LinkResult::NoUsableName { reason } => Message::new(
            false,
            "Name not linked",
            format!(
                "{} Nothing was changed.",
                reason
                    .as_deref()
                    .unwrap_or("That cannot be a RuneScape name.")
            ),
        ),
    }
}

/// Asks the RuneScape API whether a name is a player whose Event Log can be read.
///
/// Any failure other than a clean "not found" is reported as unavailable, so a network problem
/// is never mistaken for a wrong name.
async fn check_name(client: &RunescapeClient, name: &str) -> NameCheck {
    match client.player_events(name).await {
        Ok(Some(_)) => NameCheck::Found,
        Ok(None) => NameCheck::NotFound,
        Err(error) => {
            tracing::warn!(%error, name, "could not check a RuneScape name");
            NameCheck::Unavailable
        }
    }
}

/// Checks a cleaned name with the API and links it only if the player was found.
///
/// A name that fails the check is never stored.
async fn attach_name(data: &Data, participant_id: i64, name: String) -> Result<LinkResult> {
    Ok(match check_name(&data.runescape, &name).await {
        NameCheck::Found => match participants::link_name(&data.db, participant_id, &name).await? {
            LinkOutcome::Linked => LinkResult::Linked { name },
            LinkOutcome::NameTaken => LinkResult::NameTaken { name },
        },
        NameCheck::NotFound => LinkResult::NotFound { name },
        NameCheck::Unavailable => LinkResult::Unavailable { name },
    })
}

/// The name the user goes by on this server: their nickname, else their display name.
async fn server_name_of(ctx: Context<'_>) -> String {
    match ctx.author_member().await {
        Some(member) => member.display_name().to_string(),
        None => ctx.author().display_name().to_string(),
    }
}

/// Sends a private text reply.
async fn reply_private(ctx: Context<'_>, text: String) -> Result<(), Error> {
    ctx.send(poise::CreateReply::default().content(text).ephemeral(true))
        .await?;
    Ok(())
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
    let guild_id = guild_id_of(ctx)?;

    let Some(bingo) = bingos::find_by_name(&ctx.data().db, guild_id, name).await? else {
        reply_private(
            ctx,
            format!("This server has no bingo named **{}**.", name.trim()),
        )
        .await?;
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
/// run `/bingo link`. Drops are only counted from the moment you join.
#[poise::command(slash_command, guild_only)]
pub async fn join(
    ctx: Context<'_>,
    #[description = "The bingo to join"]
    #[autocomplete = "autocomplete_bingo_name"]
    bingo: String,
    #[description = "Your RuneScape name. Leave out to use your server name"] rsn: Option<String>,
) -> Result<(), Error> {
    ctx.defer_ephemeral().await?;
    let Some(bingo) = open_bingo(ctx, &bingo).await? else {
        return Ok(());
    };

    let data = ctx.data();
    let discord_id = i64::try_from(ctx.author().id.get())?;

    let participant = match participants::join(&data.db, bingo.id, discord_id).await? {
        JoinOutcome::AlreadyJoined(existing) => {
            let text = match existing.runescape_name {
                Some(name) => format!(
                    "You have already joined **{}** as **{name}**. To change your name, use `/bingo link`.",
                    bingo.name
                ),
                None => format!(
                    "You have already joined **{}**, but no RuneScape name is linked yet. Use `/bingo link` to add one.",
                    bingo.name
                ),
            };
            return reply_private(ctx, text).await;
        }
        JoinOutcome::Joined(participant) => participant,
    };

    let (result, guessed) = match pick_candidate(rsn.as_deref(), &server_name_of(ctx).await) {
        Candidate::Typed(name) => (attach_name(data, participant.id, name).await?, false),
        Candidate::FromServerName(name) => (attach_name(data, participant.id, name).await?, true),
        Candidate::Invalid(reason) => (
            LinkResult::NoUsableName {
                reason: Some(reason),
            },
            false,
        ),
        Candidate::Nothing => (LinkResult::NoUsableName { reason: None }, true),
    };

    reply_message(ctx, join_message(&bingo.name, &result, guessed)).await
}

/// Links your RuneScape name to your sign-up for a bingo, replacing any name linked before.
///
/// The name is looked up with the RuneScape API, and is linked only if that player exists and
/// has a visible Event Log. A name that fails the check is never stored, and your current name
/// stays as it was. You need to have joined the bingo first.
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
    let discord_id = i64::try_from(ctx.author().id.get())?;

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

    let result = match clean_display_name(&name) {
        Ok(name) => attach_name(data, participant.id, name).await?,
        Err(reason) => LinkResult::NoUsableName {
            reason: Some(reason),
        },
    };

    reply_message(ctx, link_message(&bingo.name, &result)).await
}

#[cfg(test)]
mod tests {
    use super::*;

    fn linked(name: &str) -> LinkResult {
        LinkResult::Linked {
            name: name.to_string(),
        }
    }

    fn not_found(name: &str) -> LinkResult {
        LinkResult::NotFound {
            name: name.to_string(),
        }
    }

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

    #[test]
    fn joining_with_a_found_name_is_good_news_that_names_the_player() {
        let message = join_message("Winter", &linked("Example"), false);

        assert!(message.good);
        assert!(message.body.contains("**Winter**"));
        assert!(message.body.contains("**Example**"));
        assert!(!message.body.contains("server name"));
    }

    #[test]
    fn a_guessed_name_says_where_it_came_from() {
        let message = join_message("Winter", &linked("Example"), true);
        assert!(message.body.contains("server name"));
    }

    #[test]
    fn every_failed_join_tells_the_user_to_run_link_with_the_bingo_name() {
        let results = [
            not_found("Example"),
            LinkResult::NameTaken {
                name: "Example".to_string(),
            },
            LinkResult::Unavailable {
                name: "Example".to_string(),
            },
            LinkResult::NoUsableName { reason: None },
            LinkResult::NoUsableName {
                reason: Some("The RuneScape name is empty.".to_string()),
            },
        ];

        for result in results {
            let message = join_message("Winter", &result, false);
            assert!(!message.good, "{result:?} should be a warning");
            assert!(message.body.contains("/bingo link"), "{result:?}");
            assert!(message.body.contains("**Winter**"), "{result:?}");
            assert!(message.body.contains("will not count"), "{result:?}");
        }
    }

    #[test]
    fn a_name_not_found_while_joining_mentions_the_event_log() {
        let message = join_message("Winter", &not_found("Example"), false);
        assert!(message.body.contains("Event Log"));
    }

    #[test]
    fn an_unavailable_api_is_not_described_as_a_wrong_name() {
        let result = LinkResult::Unavailable {
            name: "Example".to_string(),
        };

        let message = join_message("Winter", &result, false);

        assert!(message.body.contains("did not answer"));
        assert!(!message.body.contains("could not find a RuneScape player"));
    }

    #[test]
    fn link_replies_say_nothing_was_changed_when_it_fails() {
        for result in [
            not_found("Example"),
            LinkResult::NameTaken {
                name: "Example".to_string(),
            },
            LinkResult::Unavailable {
                name: "Example".to_string(),
            },
            LinkResult::NoUsableName { reason: None },
        ] {
            let message = link_message("Winter", &result);
            assert!(!message.good, "{result:?}");
            assert!(
                message.body.contains("nothing was changed")
                    || message.body.contains("Nothing was changed"),
                "{result:?}"
            );
        }
    }

    #[test]
    fn a_successful_link_is_good_news() {
        let message = link_message("Winter", &linked("Example"));
        assert!(message.good);
        assert!(message.body.contains("**Example**"));
    }
}
