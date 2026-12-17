use chrono::{DateTime, Utc};
use poise::serenity_prelude as serenity;
use serenity::{CreateEmbed, CreateEmbedFooter};

use crate::commands::bingo::summary::status_label;
use crate::commands::common::{guild_id_of, reply_private};
use crate::commands::pagination::{PageView, page_count, paged_reply};
use crate::db::bingos::{self, Bingo};
use crate::db::status::Status;
use crate::state::{Context, Error};

const BINGOS_PER_PAGE: i64 = 10;

/// The statuses a user can filter `/bingo list` by.
#[derive(Debug, Clone, Copy, poise::ChoiceParameter)]
pub enum StatusChoice {
    Running,
    Upcoming,
    Ended,
}

impl From<StatusChoice> for Status {
    fn from(choice: StatusChoice) -> Self {
        match choice {
            StatusChoice::Running => Status::Running,
            StatusChoice::Upcoming => Status::Upcoming,
            StatusChoice::Ended => Status::Ended,
        }
    }
}

/// One line of the bingo list: name, status, start and end dates, and board size.
///
/// Dates are Discord timestamps, which each reader sees in their own timezone.
fn bingo_line(bingo: &Bingo, now: DateTime<Utc>) -> String {
    format!(
        "**{}** · {} · <t:{}:d> to <t:{}:d> · {}x{}",
        bingo.name,
        status_label(bingo.status_at(now)),
        bingo.starts_at.timestamp(),
        bingo.ends_at.timestamp(),
        bingo.board_rows,
        bingo.board_columns,
    )
}

/// Lists this server's bingos, ten to a page.
///
/// Running bingos come first, then upcoming ones with the soonest first, then ended ones with the
/// most recent first. The reply is private to the person who ran the command.
#[poise::command(slash_command, guild_only)]
pub async fn list(
    ctx: Context<'_>,
    #[description = "Only show bingos with this status"] status: Option<StatusChoice>,
) -> Result<(), Error> {
    let pool = &ctx.data().db;
    let guild_id = guild_id_of(ctx)?;
    let status = status.map(Status::from);

    if bingos::count_for_guild(pool, guild_id, status, Utc::now()).await? == 0 {
        return reply_private(ctx, "This server has no bingos to show.").await;
    }

    paged_reply(ctx, move |page| async move {
        let now = Utc::now();
        let total = bingos::count_for_guild(pool, guild_id, status, now).await?;
        let total_pages = page_count(total, BINGOS_PER_PAGE);
        let found = bingos::list_for_guild(
            pool,
            guild_id,
            status,
            now,
            BINGOS_PER_PAGE,
            page * BINGOS_PER_PAGE,
        )
        .await?;

        let lines = found
            .iter()
            .map(|bingo| bingo_line(bingo, now))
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

        let line = bingo_line(&winter, at("2026-12-10T00:00:00Z"));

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

        let before = bingo_line(&winter, at("2026-11-01T00:00:00Z"));
        let after = bingo_line(&winter, at("2027-02-01T00:00:00Z"));

        assert!(before.contains("· Upcoming ·"));
        assert!(after.contains("· Ended ·"));
    }

    #[test]
    fn status_choices_map_to_database_statuses() {
        assert_eq!(Status::from(StatusChoice::Running), Status::Running);
        assert_eq!(Status::from(StatusChoice::Upcoming), Status::Upcoming);
        assert_eq!(Status::from(StatusChoice::Ended), Status::Ended);
    }
}
