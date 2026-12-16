use chrono::{DateTime, NaiveDate, NaiveTime, Utc};
use poise::serenity_prelude as serenity;
use serenity::{AutocompleteChoice, CreateAutocompleteResponse, CreateEmbed, CreateEmbedFooter};

use crate::commands::pagination::{PageView, page_count, paged_reply};
use crate::commands::signup::{join, link};
use crate::db::bingos::{self, Bingo, BingoStats, CreateOutcome, NewBingo};
use crate::db::status::Status;
use crate::state::{Context, Error};

const MAX_NAME_CHARS: usize = 100;
const BINGOS_PER_PAGE: i64 = 10;
const AUTOCOMPLETE_LIMIT: i64 = 25;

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

/// The word shown for a status.
fn status_label(status: Status) -> &'static str {
    match status {
        Status::Running => "Running",
        Status::Upcoming => "Upcoming",
        Status::Ended => "Ended",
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

/// The embed `/bingo info` shows for one bingo.
fn info_embed(bingo: &Bingo, stats: &BingoStats, now: DateTime<Utc>) -> CreateEmbed {
    let cells = i64::from(bingo.board_rows) * i64::from(bingo.board_columns);
    let players = if stats.participants == 1 {
        "player"
    } else {
        "players"
    };

    CreateEmbed::new()
        .title(&bingo.name)
        .description(format!(
            "**{}**\nStarts <t:{}:F>\nEnds <t:{}:F>",
            status_label(bingo.status_at(now)),
            bingo.starts_at.timestamp(),
            bingo.ends_at.timestamp(),
        ))
        .field(
            "Board",
            format!(
                "{} rows x {} columns ({cells} cells)",
                bingo.board_rows, bingo.board_columns
            ),
            false,
        )
        .field(
            "Players",
            format!(
                "{} {players}, {} with a RuneScape name",
                stats.participants, stats.linked_players
            ),
            false,
        )
        .field("Teams", stats.teams.to_string(), true)
        .field("Tiles", format!("{} of {cells} filled", stats.tiles), true)
}

/// The guild the command ran in, as the signed integer the database stores.
pub(crate) fn guild_id_of(ctx: Context<'_>) -> Result<i64, Error> {
    let guild_id = ctx
        .guild_id()
        .ok_or_else(|| anyhow::anyhow!("command ran outside a guild"))?;
    Ok(i64::try_from(guild_id.get())?)
}

/// Suggests the names of this server's bingos that contain what the user has typed so far.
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

/// Parses a `YYYY-MM-DD` date as midnight UTC, which is RuneScape's daily reset.
///
/// Bingos start and end at reset, so a date alone is enough to place them in time.
fn reset_on(input: &str) -> Result<DateTime<Utc>, String> {
    let date = NaiveDate::parse_from_str(input.trim(), "%Y-%m-%d").map_err(|_| {
        format!(
            "`{}` is not a date. Use the form YYYY-MM-DD, like 2026-12-03.",
            input.trim()
        )
    })?;
    Ok(date.and_time(NaiveTime::MIN).and_utc())
}

/// Checks the `/bingo create` input and turns it into a [`NewBingo`].
///
/// The end date is exclusive: the bingo ends at 00:00 UTC on that day. A start date earlier than
/// today (UTC) is refused; starting today is allowed. Errors are written for the person who ran
/// the command, so they can be shown as they are.
fn build_new_bingo(
    guild_id: i64,
    name: &str,
    start: &str,
    end: &str,
    board_rows: i32,
    board_columns: i32,
    now: DateTime<Utc>,
) -> Result<NewBingo, String> {
    let name = name.trim();
    if name.is_empty() || name.chars().count() > MAX_NAME_CHARS {
        return Err(format!(
            "The name must be between 1 and {MAX_NAME_CHARS} characters."
        ));
    }

    if board_rows < 1 || board_columns < 1 {
        return Err("The board needs at least 1 row and 1 column.".to_string());
    }

    let starts_at = reset_on(start)?;
    let ends_at = reset_on(end)?;

    if starts_at.date_naive() < now.date_naive() {
        return Err("The start date is in the past.".to_string());
    }
    if ends_at <= starts_at {
        return Err("The end date must be after the start date.".to_string());
    }

    Ok(NewBingo {
        guild_id,
        name: name.to_string(),
        starts_at,
        ends_at,
        board_rows,
        board_columns,
    })
}

/// Manage bingos on this server.
#[poise::command(
    slash_command,
    guild_only,
    subcommands("create", "list", "info", "join", "link"),
    subcommand_required
)]
pub async fn bingo(_ctx: Context<'_>) -> Result<(), Error> {
    Ok(())
}

/// Creates a bingo that runs from one daily reset to another.
///
/// Dates are `YYYY-MM-DD` and always mean 00:00 UTC, RuneScape's reset. The bingo ends at the
/// start of the end date. The reply shows both times in each reader's own timezone.
#[poise::command(slash_command, guild_only, required_permissions = "MANAGE_GUILD")]
pub async fn create(
    ctx: Context<'_>,
    #[description = "Name of the bingo, unique on this server"] name: String,
    #[description = "First day, as YYYY-MM-DD (starts at reset, 00:00 UTC)"] start: String,
    #[description = "End day, as YYYY-MM-DD (ends at reset, 00:00 UTC)"] end: String,
    #[description = "Number of board rows"]
    #[min = 1]
    rows: i32,
    #[description = "Number of board columns"]
    #[min = 1]
    columns: i32,
) -> Result<(), Error> {
    let guild_id = guild_id_of(ctx)?;

    let new = match build_new_bingo(guild_id, &name, &start, &end, rows, columns, Utc::now()) {
        Ok(new) => new,
        Err(message) => {
            ctx.send(
                poise::CreateReply::default()
                    .content(message)
                    .ephemeral(true),
            )
            .await?;
            return Ok(());
        }
    };

    match bingos::create(&ctx.data().db, &new).await? {
        CreateOutcome::Created(bingo) => {
            ctx.say(format!(
                "Created **{}**: {} rows x {} columns.\nStarts <t:{}:F> and ends <t:{}:F>.",
                bingo.name,
                bingo.board_rows,
                bingo.board_columns,
                bingo.starts_at.timestamp(),
                bingo.ends_at.timestamp(),
            ))
            .await?;
        }
        CreateOutcome::NameTaken => {
            ctx.send(
                poise::CreateReply::default()
                    .content(format!(
                        "This server already has a bingo named **{}**.",
                        new.name
                    ))
                    .ephemeral(true),
            )
            .await?;
        }
    }

    Ok(())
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
        ctx.send(
            poise::CreateReply::default()
                .content("This server has no bingos to show.")
                .ephemeral(true),
        )
        .await?;
        return Ok(());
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

/// Shows one bingo's dates, status, board size and how much is set up.
///
/// Times are Discord timestamps, shown in each reader's own timezone. The reply is private to
/// the person who ran the command.
#[poise::command(slash_command, guild_only)]
pub async fn info(
    ctx: Context<'_>,
    #[description = "Name of the bingo"]
    #[autocomplete = "autocomplete_bingo_name"]
    name: String,
) -> Result<(), Error> {
    let pool = &ctx.data().db;
    let guild_id = guild_id_of(ctx)?;

    let Some(bingo) = bingos::find_by_name(pool, guild_id, &name).await? else {
        ctx.send(
            poise::CreateReply::default()
                .content(format!(
                    "This server has no bingo named **{}**.",
                    name.trim()
                ))
                .ephemeral(true),
        )
        .await?;
        return Ok(());
    };

    let stats = bingos::stats(pool, bingo.id).await?;
    ctx.send(
        poise::CreateReply::default()
            .embed(info_embed(&bingo, &stats, Utc::now()))
            .ephemeral(true),
    )
    .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn now() -> DateTime<Utc> {
        "2026-12-01T15:30:00Z".parse().unwrap()
    }

    fn build(name: &str, start: &str, end: &str) -> Result<NewBingo, String> {
        build_new_bingo(7, name, start, end, 3, 4, now())
    }

    #[test]
    fn dates_become_midnight_utc() {
        let bingo = build("Winter", "2026-12-03", "2027-01-03").unwrap();

        assert_eq!(
            bingo.starts_at,
            "2026-12-03T00:00:00Z".parse::<DateTime<Utc>>().unwrap()
        );
        assert_eq!(
            bingo.ends_at,
            "2027-01-03T00:00:00Z".parse::<DateTime<Utc>>().unwrap()
        );
        assert_eq!(
            (bingo.guild_id, bingo.board_rows, bingo.board_columns),
            (7, 3, 4)
        );
    }

    #[test]
    fn surrounding_whitespace_is_trimmed_from_the_name_and_dates() {
        let bingo = build("  Winter  ", " 2026-12-03 ", " 2027-01-03 ").unwrap();
        assert_eq!(bingo.name, "Winter");
    }

    #[test]
    fn a_malformed_date_names_the_expected_form() {
        let message = build("Winter", "12/03/2026", "2027-01-03").unwrap_err();
        assert!(message.contains("YYYY-MM-DD"));
        assert!(build("Winter", "2026-12-33", "2027-01-03").is_err());
        assert!(build("Winter", "2026-12-03", "").is_err());
    }

    #[test]
    fn starting_today_is_allowed_but_yesterday_is_not() {
        assert!(build("Winter", "2026-12-01", "2026-12-08").is_ok());
        assert!(build("Winter", "2026-11-30", "2026-12-08").is_err());
    }

    #[test]
    fn the_end_must_be_after_the_start() {
        assert!(build("Winter", "2026-12-03", "2026-12-03").is_err());
        assert!(build("Winter", "2026-12-03", "2026-12-02").is_err());
        assert!(build("Winter", "2026-12-03", "2026-12-04").is_ok());
    }

    #[test]
    fn the_name_must_be_present_and_not_too_long() {
        assert!(build("   ", "2026-12-03", "2026-12-10").is_err());
        assert!(build(&"x".repeat(100), "2026-12-03", "2026-12-10").is_ok());
        assert!(build(&"x".repeat(101), "2026-12-03", "2026-12-10").is_err());
    }

    #[test]
    fn the_board_needs_at_least_one_row_and_column() {
        let result = |rows, columns| {
            build_new_bingo(
                7,
                "Winter",
                "2026-12-03",
                "2026-12-10",
                rows,
                columns,
                now(),
            )
        };
        assert!(result(0, 3).is_err());
        assert!(result(3, 0).is_err());
        assert!(result(1, 1).is_ok());
    }
    fn bingo(name: &str, from: &str, to: &str) -> Bingo {
        Bingo {
            id: 1,
            name: name.to_string(),
            guild_id: 7,
            starts_at: from.parse().unwrap(),
            ends_at: to.parse().unwrap(),
            board_rows: 3,
            board_columns: 5,
        }
    }

    #[test]
    fn a_list_line_shows_name_status_dates_and_board_size() {
        let winter = bingo("Winter", "2026-12-03T00:00:00Z", "2027-01-03T00:00:00Z");

        let line = bingo_line(&winter, "2026-12-10T00:00:00Z".parse().unwrap());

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
        let winter = bingo("Winter", "2026-12-03T00:00:00Z", "2027-01-03T00:00:00Z");

        let before = bingo_line(&winter, "2026-11-01T00:00:00Z".parse().unwrap());
        let after = bingo_line(&winter, "2027-02-01T00:00:00Z".parse().unwrap());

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
