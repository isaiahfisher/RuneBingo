use poise::serenity_prelude as serenity;
use serenity::{Colour, CreateEmbed};

use crate::commands::money::format_gp;
use crate::db::bingos::Bingo;
use crate::db::participants::Participant;
use crate::services::linking::{LinkResult, RelinkResult};

/// A reply ready to be shown: a title, a body, and whether it is good news.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Message {
    title: String,
    body: String,
    good: bool,
}

impl Message {
    pub(crate) fn new(good: bool, title: &str, body: String) -> Self {
        Self {
            title: title.to_string(),
            body,
            good,
        }
    }

    /// Adds a paragraph to the end of the message, if there is one to add.
    pub(crate) fn with_note(mut self, note: Option<String>) -> Self {
        if let Some(note) = note {
            self.body.push_str("\n\n");
            self.body.push_str(&note);
        }
        self
    }

    /// Green for good news and orange for a warning the user needs to act on.
    pub(crate) fn into_embed(self) -> CreateEmbed {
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

/// The steps a user can take when a name did not link.
fn link_instructions(bingo_name: &str) -> String {
    format!(
        "**Next step:** run `/bingo link` with `bingo` set to **{bingo_name}** and `name` set to your exact RuneScape name.\n\n\
         If you are sure of the spelling, check that your Event Log is visible in your RuneMetrics settings. \
         The bot can only read the Event Log of public profiles."
    )
}

/// The reply to `/bingo join` for a new sign-up.
pub(crate) fn join_message(bingo_name: &str, result: &LinkResult, guessed: bool) -> Message {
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
pub(crate) fn fee_note(bingo: &Bingo, is_clan_member: bool) -> Option<String> {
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
pub(crate) fn removed_notice(bingo_name: &str) -> String {
    format!(
        "An admin removed you from **{bingo_name}**, so you cannot join it again or change your name. Ask a server admin to restore you if you think this is a mistake."
    )
}

/// Where a returning participant stands on their entry fee, or nothing for a free bingo.
pub(crate) fn payment_status(bingo: &Bingo, participant: &Participant) -> Option<String> {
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
pub(crate) fn link_message(bingo_name: &str, result: &LinkResult) -> Message {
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
pub(crate) fn relink_message(bingo_name: &str, result: &RelinkResult) -> Message {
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
            member_fee,
            guest_fee,
            ..crate::test_support::bingo()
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
