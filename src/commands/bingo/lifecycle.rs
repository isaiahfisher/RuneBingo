use chrono::{DateTime, Duration, Utc};

use crate::commands::bingo::new_bingo::reset_on;
use crate::commands::common::{
    author_id, autocomplete_bingo_name, find_bingo_or_reply, reply_private,
};
use crate::commands::confirm::{Confirmation, confirm};
use crate::db::bingos::{self, Bingo};
use crate::state::{Context, Error};

/// How many days after its end a bingo can be archived, leaving time for late polls, claims,
/// disputes and payouts.
pub const ARCHIVE_AFTER_DAYS: i64 = 10;

/// The first moment a bingo can be archived.
pub fn archivable_from(bingo: &Bingo) -> DateTime<Utc> {
    bingo.ends_at + Duration::days(ARCHIVE_AFTER_DAYS)
}

/// Why a bingo cannot be archived at `now`, or `None` when it can.
pub fn archive_refusal(bingo: &Bingo, now: DateTime<Utc>) -> Option<String> {
    let from = archivable_from(bingo);
    (now < from).then(|| {
        format!(
            "**{}** can be archived from <t:{}:F> ({ARCHIVE_AFTER_DAYS} days after it ends).",
            bingo.name,
            from.timestamp()
        )
    })
}

/// Checks a new end date typed into `/bingo extend` and returns the new end time, or explains
/// what is wrong.
///
/// The date means 00:00 UTC on that day, like `/bingo create`. A bingo that has ended cannot be
/// extended, since drops made after its end were never read and are lost once they leave the
/// player's last 20 Adventurer's Log entries. The new end must be later than the current one.
pub fn extended_end(bingo: &Bingo, end: &str, now: DateTime<Utc>) -> Result<DateTime<Utc>, String> {
    if now >= bingo.ends_at {
        return Err(format!(
            "**{}** ended <t:{}:R>, so it can no longer be extended.",
            bingo.name,
            bingo.ends_at.timestamp()
        ));
    }
    let ends_at = reset_on(end)?;
    if ends_at <= bingo.ends_at {
        return Err(format!(
            "**{}** already ends <t:{}:F>. The new end date must be later.",
            bingo.name,
            bingo.ends_at.timestamp()
        ));
    }
    Ok(ends_at)
}

/// The warning shown before a bingo is archived.
fn archive_prompt(bingo: &Bingo) -> String {
    format!(
        "Archive **{}**? It will leave `/bingo list`, autocomplete and every command that takes a bingo name, and its name can be used for a new bingo. Its board, drops, teams and payments are kept, and it still shows in `/bingo list status:Archived`. Archiving cannot be undone.",
        bingo.name
    )
}

/// Archives a bingo that ended at least 10 days ago, after you confirm.
///
/// An archived bingo leaves `/bingo list`, autocomplete and every command that takes a bingo name,
/// and its name becomes free for a new bingo. Nothing is deleted: its board, drops, teams and
/// payments stay stored, and `/bingo list status:Archived` still shows it. It cannot be undone.
/// The reply is private.
#[poise::command(
    slash_command,
    guild_only,
    check = "crate::commands::access::bingo_admin"
)]
pub async fn archive(
    ctx: Context<'_>,
    #[description = "The bingo"]
    #[autocomplete = "autocomplete_bingo_name"]
    bingo: String,
) -> Result<(), Error> {
    let Some(bingo) = find_bingo_or_reply(ctx, &bingo).await? else {
        return Ok(());
    };
    if let Some(refusal) = archive_refusal(&bingo, Utc::now()) {
        return reply_private(ctx, refusal).await;
    }
    let confirmation = Confirmation {
        prompt: archive_prompt(&bingo),
        confirm_label: "Archive",
        working: "Archiving...",
        unchanged: "Nothing was archived.",
    };
    if !confirm(ctx, confirmation).await? {
        return Ok(());
    }
    let text = if bingos::archive(&ctx.data().db, bingo.id, author_id(ctx)?, Utc::now()).await? {
        format!("Archived **{}**.", bingo.name)
    } else {
        format!("**{}** was already archived.", bingo.name)
    };
    reply_private(ctx, text).await
}

/// Pushes a bingo's end out to a later date, while it is upcoming or running.
///
/// The date is `YYYY-MM-DD` and means 00:00 UTC, RuneScape's reset, so the bingo ends at the start
/// of that day, like `/bingo create`. Drops keep counting until the new end, and the day it can be
/// archived moves with it. A bingo that has ended cannot be extended. The reply is posted in the
/// channel so players see the new end.
#[poise::command(
    slash_command,
    guild_only,
    check = "crate::commands::access::bingo_admin"
)]
pub async fn extend(
    ctx: Context<'_>,
    #[description = "The bingo"]
    #[autocomplete = "autocomplete_bingo_name"]
    bingo: String,
    #[description = "New end day, as YYYY-MM-DD (ends at reset, 00:00 UTC)"] end: String,
) -> Result<(), Error> {
    let Some(bingo) = find_bingo_or_reply(ctx, &bingo).await? else {
        return Ok(());
    };
    let ends_at = match extended_end(&bingo, &end, Utc::now()) {
        Ok(ends_at) => ends_at,
        Err(message) => return reply_private(ctx, message).await,
    };
    if !bingos::extend(&ctx.data().db, bingo.id, ends_at).await? {
        return reply_private(
            ctx,
            format!(
                "**{}** changed while you were extending it. Check it with `/bingo info` and try again.",
                bingo.name
            ),
        )
        .await;
    }
    ctx.say(format!(
        "**{}** now ends <t:{}:F> (<t:{}:R>), instead of <t:{}:F>.",
        bingo.name,
        ends_at.timestamp(),
        ends_at.timestamp(),
        bingo.ends_at.timestamp()
    ))
    .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{at, bingo};

    #[test]
    fn archiving_opens_exactly_ten_days_after_the_end() {
        let winter = bingo();
        let from = winter.ends_at + Duration::days(10);

        assert_eq!(archivable_from(&winter), from);
        assert!(archive_refusal(&winter, winter.starts_at).is_some());
        assert!(archive_refusal(&winter, from - Duration::seconds(1)).is_some());
        assert!(archive_refusal(&winter, from).is_none());
    }

    #[test]
    fn the_archive_refusal_says_when_it_becomes_possible() {
        let winter = bingo();
        let refusal = archive_refusal(&winter, winter.ends_at).unwrap();

        assert!(refusal.contains(&format!("<t:{}:F>", archivable_from(&winter).timestamp())));
        assert!(refusal.contains("10 days after it ends"));
    }

    #[test]
    fn extending_moves_the_end_to_reset_on_a_later_day() {
        let winter = bingo();

        assert_eq!(
            extended_end(&winter, "2027-01-10", at("2026-12-20T00:00:00Z")),
            Ok(at("2027-01-10T00:00:00Z"))
        );
        assert!(extended_end(&winter, "2027-01-10", at("2026-11-01T00:00:00Z")).is_ok());
    }

    #[test]
    fn the_new_end_must_be_later_and_a_real_date() {
        let winter = bingo();
        let now = at("2026-12-20T00:00:00Z");

        assert!(
            extended_end(&winter, "2027-01-03", now)
                .unwrap_err()
                .contains("must be later")
        );
        assert!(extended_end(&winter, "2027-01-02", now).is_err());
        assert!(
            extended_end(&winter, "next week", now)
                .unwrap_err()
                .contains("YYYY-MM-DD")
        );
    }

    #[test]
    fn an_ended_bingo_cannot_be_extended() {
        let winter = bingo();

        assert!(
            extended_end(&winter, "2027-02-01", winter.ends_at)
                .unwrap_err()
                .contains("can no longer be extended")
        );
    }

    #[test]
    fn the_archive_prompt_says_what_is_kept_and_that_it_is_final() {
        let text = archive_prompt(&bingo());

        assert!(text.contains("**Winter**"));
        assert!(text.contains("are kept"));
        assert!(text.contains("cannot be undone"));
    }
}
