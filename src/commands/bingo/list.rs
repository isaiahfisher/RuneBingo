use chrono::{DateTime, Utc};
use poise::serenity_prelude as serenity;
use serenity::{CreateEmbed, CreateEmbedFooter};

use crate::commands::bingo::summary::status_label;
use crate::commands::common::{guild_id_of, reply_private};
use crate::commands::pagination::{PageView, page_count, paged_reply};
use crate::db::bingos::{self, Bingo, Listing};
use crate::db::status::Status;
use crate::state::{Context, Error};

const BINGOS_PER_PAGE: i64 = 10;

/// The statuses a user can filter `/bingo list` by. Archived bingos only show when asked for.
#[derive(Debug, Clone, Copy, poise::ChoiceParameter)]
pub enum StatusChoice {
    Running,
    Upcoming,
    Ended,
    Archived,
}

impl From<Option<StatusChoice>> for Listing {
    fn from(choice: Option<StatusChoice>) -> Self {
        match choice {
            None => Listing::Current(None),
            Some(StatusChoice::Running) => Listing::Current(Some(Status::Running)),
            Some(StatusChoice::Upcoming) => Listing::Current(Some(Status::Upcoming)),
            Some(StatusChoice::Ended) => Listing::Current(Some(Status::Ended)),
            Some(StatusChoice::Archived) => Listing::Archived,
        }
    }
}

/// One line of the bingo list: name, status, start and end dates, and board size. A bingo in the
/// archived listing is labelled archived instead of ended.
///
/// Dates are Discord timestamps, which each reader sees in their own timezone.
fn bingo_line(bingo: &Bingo, listing: Listing, now: DateTime<Utc>) -> String {
    let label = match listing {
        Listing::Archived => "Archived",
        Listing::Current(_) => status_label(bingo.status_at(now)),
    };
    format!(
        "**{}** · {} · <t:{}:d> to <t:{}:d> · {}x{}",
        bingo.name,
        label,
        bingo.starts_at.timestamp(),
        bingo.ends_at.timestamp(),
        bingo.board_rows,
        bingo.board_columns,
    )
}

/// Lists this server's bingos, ten to a page.
///
/// Running bingos come first, then upcoming ones with the soonest first, then ended ones with the
/// most recent first. Archived bingos are left out unless `status` is Archived. The reply is
/// private to the person who ran the command.
#[poise::command(slash_command, guild_only)]
pub async fn list(
    ctx: Context<'_>,
    #[description = "Only show bingos with this status"] status: Option<StatusChoice>,
) -> Result<(), Error> {
    let pool = &ctx.data().db;
    let guild_id = guild_id_of(ctx)?;
    let listing = Listing::from(status);

    if bingos::count_for_guild(pool, guild_id, listing, Utc::now()).await? == 0 {
        return reply_private(ctx, "This server has no bingos to show.").await;
    }

    paged_reply(ctx, move |page| async move {
        let now = Utc::now();
        let total = bingos::count_for_guild(pool, guild_id, listing, now).await?;
        let total_pages = page_count(total, BINGOS_PER_PAGE);
        let found = bingos::list_for_guild(
            pool,
            guild_id,
            listing,
            now,
            BINGOS_PER_PAGE,
            page * BINGOS_PER_PAGE,
        )
        .await?;

        let lines = found
            .iter()
            .map(|bingo| bingo_line(bingo, listing, now))
            .collect::<Vec<_>>()
            .join("\n");
        let embed = CreateEmbed::new()
            .title("Bingos")
            .description(lines)
            .footer(CreateEmbedFooter::new(format!(
                "Page {} of {total_pages} · {total} bingos",
                page + 1
            )));
        Ok(PageView { embed, total_pages })
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{at, bingo};

    #[test]
    fn a_list_line_shows_name_status_dates_and_board_size() {
        let winter = Bingo {
            board_columns: 5,
            ..bingo()
        };

        let line = bingo_line(&winter, Listing::Current(None), at("2026-12-10T00:00:00Z"));

        assert_eq!(
            line,
            format!(
                "**Winter** · Running · <t:{}:d> to <t:{}:d> · 3x5",
                winter.starts_at.timestamp(),
                winter.ends_at.timestamp()
            )
        );
    }

    #[test]
    fn a_list_line_reports_upcoming_and_ended() {
        let winter = bingo();

        let current = Listing::Current(None);
        let before = bingo_line(&winter, current, at("2026-11-01T00:00:00Z"));
        let after = bingo_line(&winter, current, at("2027-02-01T00:00:00Z"));
        let archived = bingo_line(&winter, Listing::Archived, at("2027-02-01T00:00:00Z"));

        assert!(before.contains("· Upcoming ·"));
        assert!(after.contains("· Ended ·"));
        assert!(archived.contains("· Archived ·"));
    }

    #[test]
    fn status_choices_map_to_listings() {
        assert_eq!(Listing::from(None), Listing::Current(None));
        assert_eq!(
            Listing::from(Some(StatusChoice::Running)),
            Listing::Current(Some(Status::Running))
        );
        assert_eq!(
            Listing::from(Some(StatusChoice::Upcoming)),
            Listing::Current(Some(Status::Upcoming))
        );
        assert_eq!(
            Listing::from(Some(StatusChoice::Ended)),
            Listing::Current(Some(Status::Ended))
        );
        assert_eq!(
            Listing::from(Some(StatusChoice::Archived)),
            Listing::Archived
        );
    }
}
