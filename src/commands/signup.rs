use anyhow::Result;
use chrono::Utc;
use poise::serenity_prelude as serenity;
use serenity::{Colour, CreateEmbed};

use crate::commands::bingo::{autocomplete_bingo_name, find_bingo_or_reply};
use crate::commands::money::format_gp;
use crate::db::bingos::Bingo;
use crate::db::participants::{self, JoinOutcome, LinkOutcome, Participant};
use crate::db::relinks;
use crate::db::status::Status;
use crate::runescape::RunescapeClient;
use crate::runescape::names::clean_display_name;
use crate::state::{Context, Data, Error};

/// What the RuneScape API says about a name.
pub(crate) enum NameCheck {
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

/// What came of asking to change an already linked RuneScape name.
#[derive(Debug, PartialEq, Eq)]
enum RelinkResult {
    Requested { name: String, current: String },
    AlreadyLinked { name: String },
    Failed(LinkResult),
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

    /// Adds a paragraph to the end of the message, if there is one to add.
    fn with_note(mut self, note: Option<String>) -> Self {
        if let Some(note) = note {
            self.body.push_str("\n\n");
            self.body.push_str(&note);
        }
        self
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

/// The fee a new participant owes, with how it gets marked paid, or nothing for a free bingo.
fn fee_note(bingo: &Bingo, is_clan_member: bool) -> Option<String> {
    let fee = bingo.fee_for(is_clan_member);
    if fee == 0 {
        return None;
    }

    let rate = if is_clan_member {
        "clan member rate"
    } else {
        "guest rate"
    };
    Some(format!(
        "**Entry fee:** {} ({rate}). An admin marks you as paid once it has been received.",
        format_gp(fee)
    ))
}

/// What a removed participant is told when they try to join or link again.
fn removed_notice(bingo_name: &str) -> String {
    format!(
        "An admin removed you from **{bingo_name}**, so you cannot join it again or change your name. Ask a server admin to restore you if you think this is a mistake."
    )
}

/// Where a returning participant stands on their entry fee, or nothing for a free bingo.
fn payment_status(bingo: &Bingo, participant: &Participant) -> Option<String> {
    let fee = bingo.fee_for(participant.is_clan_member);
    if fee == 0 {
        return None;
    }

    Some(if participant.has_paid() {
        "Your entry fee is marked as paid.".to_string()
    } else {
        format!(
            "Your entry fee of {} is not marked as paid yet.",
            format_gp(fee)
        )
    })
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

/// The reply to `/bingo link` for someone who already has a name linked.
fn relink_message(bingo_name: &str, result: &RelinkResult) -> Message {
    match result {
        RelinkResult::Requested { name, current } => Message::new(
            true,
            "Relink requested",
            format!(
                "Your request to change your name in **{bingo_name}** from **{current}** to **{name}** is waiting for a bingo admin to approve it. \
                 **{current}** stays linked until then. Running `/bingo link` again replaces this request."
            ),
        ),
        RelinkResult::AlreadyLinked { name } => Message::new(
            false,
            "Already linked",
            format!("**{name}** is already linked to your sign-up for **{bingo_name}**."),
        ),
        RelinkResult::Failed(result) => link_message(bingo_name, result),
    }
}

/// Files a request to change the name linked to a sign-up, after checking the new name.
///
/// The name goes through the same checks as a first link, and a name already used by another
/// player is refused straight away. The linked name only changes when an admin approves.
async fn request_relink(
    data: &Data,
    bingo_id: i64,
    participant: &Participant,
    current: &str,
    name: String,
) -> Result<RelinkResult> {
    if name.eq_ignore_ascii_case(current) {
        return Ok(RelinkResult::AlreadyLinked { name });
    }

    match check_name(&data.runescape, &name).await {
        NameCheck::NotFound => return Ok(RelinkResult::Failed(LinkResult::NotFound { name })),
        NameCheck::Unavailable => {
            return Ok(RelinkResult::Failed(LinkResult::Unavailable { name }));
        }
        NameCheck::Found => {}
    }

    if participants::name_in_use(&data.db, bingo_id, participant.id, &name).await? {
        return Ok(RelinkResult::Failed(LinkResult::NameTaken { name }));
    }

    relinks::request(&data.db, participant.id, &name, Some(current)).await?;
    Ok(RelinkResult::Requested {
        name,
        current: current.to_string(),
    })
}

/// Asks the RuneScape API whether a name is a player whose Event Log can be read.
///
/// Any failure other than a clean "not found" is reported as unavailable, so a network problem
/// is never mistaken for a wrong name.
pub(crate) async fn check_name(client: &RunescapeClient, name: &str) -> NameCheck {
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
    let discord_id = i64::try_from(ctx.author().id.get())?;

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
            let result = request_relink(data, bingo.id, &participant, current, name).await?;
            relink_message(&bingo.name, &result)
        }
        None => {
            let result = attach_name(data, participant.id, name).await?;
            link_message(&bingo.name, &result)
        }
    };
    reply_message(ctx, message).await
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
    fn bingo_with_fees(member_fee: i64, guest_fee: i64) -> Bingo {
        Bingo {
            id: 1,
            name: "Winter".to_string(),
            guild_id: 1,
            starts_at: "2026-12-03T00:00:00Z".parse().unwrap(),
            ends_at: "2027-01-03T00:00:00Z".parse().unwrap(),
            board_rows: 3,
            board_columns: 3,
            member_fee,
            guest_fee,
        }
    }

    fn participant(is_clan_member: bool, paid: bool) -> Participant {
        Participant {
            id: 1,
            bingo_id: 1,
            discord_id: 1,
            runescape_name: None,
            created_at: "2026-12-03T00:00:00Z".parse().unwrap(),
            is_clan_member,
            paid_at: paid.then(|| "2026-12-04T00:00:00Z".parse().unwrap()),
            paid_by: paid.then_some(99),
            removed_at: None,
            removed_by: None,
            rejoined_at: None,
        }
    }

    #[test]
    fn the_removed_notice_names_the_bingo_and_points_to_an_admin() {
        let text = removed_notice("Winter");

        assert!(text.contains("**Winter**"));
        assert!(text.contains("cannot join it again"));
        assert!(text.contains("server admin"));
    }

    #[test]
    fn a_free_bingo_has_no_fee_note() {
        assert_eq!(fee_note(&bingo_with_fees(0, 0), true), None);
        assert_eq!(fee_note(&bingo_with_fees(0, 5_000_000), true), None);
    }

    #[test]
    fn the_fee_note_states_the_rate_that_applies() {
        let bingo = bingo_with_fees(2_000_000, 5_000_000);

        let member = fee_note(&bingo, true).unwrap();
        let guest = fee_note(&bingo, false).unwrap();

        assert!(member.contains("2,000,000 gp") && member.contains("clan member rate"));
        assert!(guest.contains("5,000,000 gp") && guest.contains("guest rate"));
    }

    #[test]
    fn a_note_is_added_as_its_own_paragraph() {
        let message =
            Message::new(true, "Title", "Body.".to_string()).with_note(Some("Note.".to_string()));
        assert_eq!(message.body, "Body.\n\nNote.");

        let unchanged = Message::new(true, "Title", "Body.".to_string()).with_note(None);
        assert_eq!(unchanged.body, "Body.");
    }

    #[test]
    fn payment_status_reports_paid_and_unpaid() {
        let bingo = bingo_with_fees(2_000_000, 5_000_000);

        let unpaid = payment_status(&bingo, &participant(false, false)).unwrap();
        let paid = payment_status(&bingo, &participant(false, true)).unwrap();

        assert!(unpaid.contains("5,000,000 gp") && unpaid.contains("not marked as paid"));
        assert_eq!(paid, "Your entry fee is marked as paid.");
        assert_eq!(
            payment_status(&bingo_with_fees(0, 0), &participant(false, false)),
            None
        );
    }

    #[test]
    fn a_relink_request_says_the_old_name_stays_until_approved() {
        let message = relink_message(
            "Winter",
            &RelinkResult::Requested {
                name: "Test Player".to_string(),
                current: "Example".to_string(),
            },
        );

        assert!(message.good);
        assert!(message.body.contains("from **Example** to **Test Player**"));
        assert!(message.body.contains("bingo admin to approve"));
        assert!(message.body.contains("**Example** stays linked"));
    }

    #[test]
    fn relinking_to_the_same_name_is_not_a_request() {
        let message = relink_message(
            "Winter",
            &RelinkResult::AlreadyLinked {
                name: "Example".to_string(),
            },
        );

        assert!(!message.good);
        assert!(message.body.contains("already linked"));
    }

    #[test]
    fn a_failed_relink_reuses_the_link_failure_text() {
        let failure = LinkResult::NotFound {
            name: "Nobody".to_string(),
        };
        let expected = link_message("Winter", &failure);

        assert_eq!(
            relink_message("Winter", &RelinkResult::Failed(failure)),
            expected
        );
    }
}
