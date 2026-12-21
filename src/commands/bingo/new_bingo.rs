use chrono::{DateTime, NaiveDate, NaiveTime, Utc};

use crate::commands::money::parse_gp;
use crate::db::bingos::NewBingo;

const MAX_NAME_CHARS: usize = 100;

/// Parses a `YYYY-MM-DD` date as midnight UTC, which is RuneScape's daily reset.
///
/// Bingos start and end at reset, so a date alone is enough to place them in time.
pub(crate) fn reset_on(input: &str) -> Result<DateTime<Utc>, String> {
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
    pub(crate) team_size: Option<i32>,
}

/// Checks the `/bingo create` input and turns it into a [`NewBingo`].
///
/// The end date is exclusive: the bingo ends at 00:00 UTC on that day. A start date earlier than
/// today (UTC) is refused; starting today is allowed. Entry fees are read with [`parse_gp`], so
/// `5m` and `500k` work, and a missing fee means free. A team size, when given, must be at least 1,
/// and a missing one means teams have no limit. Errors are written for the person who ran the
/// command, so they can be shown as they are.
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

    if input.team_size.is_some_and(|size| size < 1) {
        return Err("The team size must be at least 1.".to_string());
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
        team_size: input.team_size,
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
            team_size: None,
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
    fn a_team_size_is_carried_into_the_new_bingo_and_below_one_is_refused() {
        let mut typed = input("Winter", "2026-12-03", "2027-01-03");
        assert_eq!(build_new_bingo(7, &typed, now()).unwrap().team_size, None);

        typed.team_size = Some(4);
        assert_eq!(
            build_new_bingo(7, &typed, now()).unwrap().team_size,
            Some(4)
        );

        typed.team_size = Some(0);
        assert_eq!(
            build_new_bingo(7, &typed, now()),
            Err("The team size must be at least 1.".to_string())
        );
    }
}
