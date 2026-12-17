use chrono::{DateTime, NaiveDate, NaiveTime, Utc};
use poise::serenity_prelude as serenity;
use serenity::{AutocompleteChoice, CreateAutocompleteResponse, CreateEmbed, CreateEmbedFooter};

use crate::commands::create_wizard::{self, CreateDraft};
use crate::commands::money::{format_gp, parse_gp};
use crate::commands::pagination::{PageView, page_count, paged_reply};
use crate::commands::relink::relink;
use crate::commands::remove::{remove, restore};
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

    let mut embed = CreateEmbed::new()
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
        .field("Tiles", format!("{} of {cells} filled", stats.tiles), true);

    let fees = fee_summary(bingo);
    if let Some(fees) = &fees {
        embed = embed.field("Entry fee", fees, false);
    }
    if let Some(payments) = payment_summary(stats, fees.is_some()) {
        embed = embed.field("Payments", payments, false);
    }
    embed
}

/// The entry fees as shown to players, or nothing when the bingo is free.
pub(crate) fn fee_summary(bingo: &Bingo) -> Option<String> {
    if bingo.member_fee == 0 && bingo.guest_fee == 0 {
        return None;
    }
    Some(format!(
        "Clan member: {} · Guest: {}",
        format_gp(bingo.member_fee),
        format_gp(bingo.guest_fee)
    ))
}

/// The money side of a bingo, or nothing when there is neither an entry fee nor a donation.
///
/// With an entry fee, the first line says how many players have paid and how much has been
/// collected against what is expected. When there are donations, they follow on their own line
/// together with the total of fees and donations.
fn payment_summary(stats: &BingoStats, has_fees: bool) -> Option<String> {
    let mut lines = Vec::new();
    if has_fees {
        lines.push(format!(
            "{} of {} players paid · {} of {} collected",
            stats.paid_players,
            stats.participants,
            format_gp(stats.collected_fees),
            format_gp(stats.expected_fees)
        ));
    }
    if stats.donations > 0 {
        lines.push(format!("Donations: {}", format_gp(stats.donations)));
        lines.push(format!(
            "Total: {}",
            format_gp(stats.collected_fees + stats.donations)
        ));
    }
    (!lines.is_empty()).then(|| lines.join("\n"))
}

/// The guild the command ran in, as the signed integer the database stores.
pub(crate) fn guild_id_of(ctx: Context<'_>) -> Result<i64, Error> {
    let guild_id = ctx
        .guild_id()
        .ok_or_else(|| anyhow::anyhow!("command ran outside a guild"))?;
    Ok(i64::try_from(guild_id.get())?)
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
            ctx.send(
                poise::CreateReply::default()
                    .content(format!(
                        "This server has no bingo named **{}**.",
                        name.trim()
                    ))
                    .ephemeral(true),
            )
            .await?;
            Ok(None)
        }
    }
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

/// The raw values typed into `/bingo create`, before they are checked.
pub(crate) struct BingoInput<'a> {
    pub(crate) name: &'a str,
    pub(crate) start: &'a str,
    pub(crate) end: &'a str,
    pub(crate) board_rows: i32,
    pub(crate) board_columns: i32,
    pub(crate) member_fee: Option<&'a str>,
    pub(crate) guest_fee: Option<&'a str>,
}

/// Checks the `/bingo create` input and turns it into a [`NewBingo`].
///
/// The end date is exclusive: the bingo ends at 00:00 UTC on that day. A start date earlier than
/// today (UTC) is refused; starting today is allowed. Entry fees are read with [`parse_gp`], so
/// `5m` and `500k` work, and a missing fee means free. Errors are written for the person who ran the command, so they can be
/// shown as they are.
pub(crate) fn build_new_bingo(
    guild_id: i64,
    input: &BingoInput<'_>,
    now: DateTime<Utc>,
) -> Result<NewBingo, String> {
    let name = input.name.trim();
    if name.is_empty() || name.chars().count() > MAX_NAME_CHARS {
        return Err(format!(
            "The name must be between 1 and {MAX_NAME_CHARS} characters."
        ));
    }

    if input.board_rows < 1 || input.board_columns < 1 {
        return Err("The board needs at least 1 row and 1 column.".to_string());
    }

    let member_fee = parse_fee(input.member_fee, "member fee")?;
    let guest_fee = parse_fee(input.guest_fee, "guest fee")?;

    let starts_at = reset_on(input.start)?;
    let ends_at = reset_on(input.end)?;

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
        board_rows: input.board_rows,
        board_columns: input.board_columns,
        member_fee,
        guest_fee,
    })
}

/// Reads an optional fee typed into `/bingo create`, where leaving it out means free.
///
/// The error names which fee was wrong, since both are typed in one command.
fn parse_fee(input: Option<&str>, which: &str) -> Result<i64, String> {
    match input {
        None => Ok(0),
        Some(text) => parse_gp(text).map_err(|message| format!("The {which}: {message}")),
    }
}

/// Manage bingos on this server.
#[poise::command(
    slash_command,
    guild_only,
    subcommands(
        "create", "list", "info", "join", "link", "remove", "restore", "relink"
    ),
    subcommand_required
)]
pub async fn bingo(_ctx: Context<'_>) -> Result<(), Error> {
    Ok(())
}

/// The public announcement posted when a bingo has been created.
pub(crate) fn created_message(bingo: &Bingo) -> String {
    let fees = fee_summary(bingo)
        .map(|fees| format!("\nEntry fee: {fees}."))
        .unwrap_or_default();
    format!(
        "Created **{}**: {} rows x {} columns.\nStarts <t:{}:F> and ends <t:{}:F>.{fees}",
        bingo.name,
        bingo.board_rows,
        bingo.board_columns,
        bingo.starts_at.timestamp(),
        bingo.ends_at.timestamp(),
    )
}

/// Creates a bingo that runs from one daily reset to another.
///
/// Give the name, start, end, rows and columns to create it in one step, with the fees as
/// optional extras. Leave any of those five out and a guided form opens instead, pre-filled with
/// what you did give, followed by a summary you confirm with a button. Dates are `YYYY-MM-DD`
/// and always mean 00:00 UTC, RuneScape's reset. The bingo ends at the start of the end date.
/// Fees accept abbreviations such as `5m` and `500k`.
#[allow(clippy::too_many_arguments)]
#[poise::command(
    slash_command,
    guild_only,
    check = "crate::commands::access::bingo_admin"
)]
pub async fn create(
    ctx: Context<'_>,
    #[description = "Name of the bingo, unique on this server"] name: Option<String>,
    #[description = "First day, as YYYY-MM-DD (starts at reset, 00:00 UTC)"] start: Option<String>,
    #[description = "End day, as YYYY-MM-DD (ends at reset, 00:00 UTC)"] end: Option<String>,
    #[description = "Number of board rows"]
    #[min = 1]
    rows: Option<i32>,
    #[description = "Number of board columns"]
    #[min = 1]
    columns: Option<i32>,
    #[description = "Entry fee for clan members, like 5m or 500k. Leave out for free"]
    member_fee: Option<String>,
    #[description = "Entry fee for guests, like 5m or 500k. Leave out for free"] guest_fee: Option<
        String,
    >,
) -> Result<(), Error> {
    let guild_id = guild_id_of(ctx)?;

    let draft = CreateDraft {
        name: name.unwrap_or_default(),
        start: start.unwrap_or_default(),
        end: end.unwrap_or_default(),
        rows: rows.map(|rows| rows.to_string()).unwrap_or_default(),
        columns: columns
            .map(|columns| columns.to_string())
            .unwrap_or_default(),
        member_fee: member_fee.unwrap_or_default(),
        guest_fee: guest_fee.unwrap_or_default(),
    };

    if !draft.is_complete() {
        return create_wizard::run(ctx, guild_id, draft).await;
    }

    let new = match draft.validate(guild_id, Utc::now()) {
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
            ctx.say(created_message(&bingo)).await?;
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

    fn input<'a>(name: &'a str, start: &'a str, end: &'a str) -> BingoInput<'a> {
        BingoInput {
            name,
            start,
            end,
            board_rows: 3,
            board_columns: 4,
            member_fee: None,
            guest_fee: None,
        }
    }

    fn build(name: &str, start: &str, end: &str) -> Result<NewBingo, String> {
        build_new_bingo(7, &input(name, start, end), now())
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
            let mut sized = input("Winter", "2026-12-03", "2026-12-10");
            sized.board_rows = rows;
            sized.board_columns = columns;
            build_new_bingo(7, &sized, now())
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
            member_fee: 2_000_000,
            guest_fee: 5_000_000,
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
    #[test]
    fn fees_default_to_free_and_are_carried_into_the_new_bingo() {
        let free = build("Winter", "2026-12-03", "2026-12-10").unwrap();
        assert_eq!((free.member_fee, free.guest_fee), (0, 0));

        let mut paid = input("Winter", "2026-12-03", "2026-12-10");
        paid.member_fee = Some("2m");
        paid.guest_fee = Some("5M");
        let bingo = build_new_bingo(7, &paid, now()).unwrap();
        assert_eq!((bingo.member_fee, bingo.guest_fee), (2_000_000, 5_000_000));
    }

    #[test]
    fn negative_fees_are_refused() {
        let mut negative = input("Winter", "2026-12-03", "2026-12-10");
        negative.member_fee = Some("-1");
        assert!(build_new_bingo(7, &negative, now()).is_err());

        let mut negative = input("Winter", "2026-12-03", "2026-12-10");
        negative.guest_fee = Some("-1m");
        assert!(build_new_bingo(7, &negative, now()).is_err());
    }

    #[test]
    fn abbreviated_fees_are_read_exactly() {
        let mut abbreviated = input("Winter", "2026-12-03", "2026-12-10");
        abbreviated.member_fee = Some("500k");
        abbreviated.guest_fee = Some("1.5m");

        let bingo = build_new_bingo(7, &abbreviated, now()).unwrap();

        assert_eq!((bingo.member_fee, bingo.guest_fee), (500_000, 1_500_000));
    }

    #[test]
    fn a_bad_fee_error_names_which_fee_it_was() {
        let mut bad = input("Winter", "2026-12-03", "2026-12-10");
        bad.guest_fee = Some("lots");

        let message = build_new_bingo(7, &bad, now()).unwrap_err();

        assert!(message.starts_with("The guest fee:"));
        assert!(message.contains("lots"));

        let mut bad = input("Winter", "2026-12-03", "2026-12-10");
        bad.member_fee = Some("1.2345k");
        assert!(
            build_new_bingo(7, &bad, now())
                .unwrap_err()
                .starts_with("The member fee:")
        );
    }

    #[test]
    fn the_fee_summary_is_hidden_for_a_free_bingo() {
        let mut free = bingo("Winter", "2026-12-03T00:00:00Z", "2027-01-03T00:00:00Z");
        free.member_fee = 0;
        free.guest_fee = 0;
        assert_eq!(fee_summary(&free), None);

        let paid = bingo("Winter", "2026-12-03T00:00:00Z", "2027-01-03T00:00:00Z");
        assert_eq!(
            fee_summary(&paid).unwrap(),
            "Clan member: 2,000,000 gp · Guest: 5,000,000 gp"
        );
    }

    fn stats(collected_fees: i64, donations: i64) -> BingoStats {
        BingoStats {
            participants: 4,
            linked_players: 3,
            teams: 0,
            tiles: 0,
            paid_players: 2,
            expected_fees: 14_000_000,
            collected_fees,
            donations,
        }
    }

    #[test]
    fn the_payment_summary_compares_collected_with_expected() {
        assert_eq!(
            payment_summary(&stats(7_000_000, 0), true).unwrap(),
            "2 of 4 players paid · 7,000,000 gp of 14,000,000 gp collected"
        );
    }

    #[test]
    fn donations_get_their_own_line_and_a_total_with_the_fees() {
        assert_eq!(
            payment_summary(&stats(7_000_000, 3_000_000), true).unwrap(),
            "2 of 4 players paid · 7,000,000 gp of 14,000,000 gp collected\nDonations: 3,000,000 gp\nTotal: 10,000,000 gp"
        );
    }

    #[test]
    fn a_free_bingo_shows_only_its_donations() {
        assert_eq!(
            payment_summary(&stats(0, 3_000_000), false).unwrap(),
            "Donations: 3,000,000 gp\nTotal: 3,000,000 gp"
        );
    }

    #[test]
    fn a_free_bingo_without_donations_has_no_payment_summary() {
        assert_eq!(payment_summary(&stats(0, 0), false), None);
    }
}
