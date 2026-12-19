use chrono::{DateTime, Datelike, Duration, Utc};

/// A bingo's dates as a poster shows them, such as `Jan 12 – 25, 2027`.
///
/// A bingo ends at the reset that starts its end date, so the last day shown is the day before
/// `ends_at`. The month and year are only repeated where they change.
pub fn date_range(starts_at: DateTime<Utc>, ends_at: DateTime<Utc>) -> String {
    let first = starts_at.date_naive();
    let last = (ends_at - Duration::days(1)).date_naive().max(first);
    if first == last {
        return first.format("%b %-d, %Y").to_string();
    }
    if first.year() != last.year() {
        return format!(
            "{} – {}",
            first.format("%b %-d, %Y"),
            last.format("%b %-d, %Y")
        );
    }
    if first.month() != last.month() {
        return format!("{} – {}", first.format("%b %-d"), last.format("%b %-d, %Y"));
    }
    format!("{} – {}", first.format("%b %-d"), last.format("%-d, %Y"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn day(text: &str) -> DateTime<Utc> {
        format!("{text}T00:00:00Z").parse().unwrap()
    }

    #[test]
    fn the_end_date_is_exclusive() {
        assert_eq!(
            date_range(day("2027-01-12"), day("2027-01-26")),
            "Jan 12 – 25, 2027"
        );
    }

    #[test]
    fn a_new_month_is_named() {
        assert_eq!(
            date_range(day("2027-01-30"), day("2027-02-13")),
            "Jan 30 – Feb 12, 2027"
        );
    }

    #[test]
    fn a_new_year_is_named_on_both_sides() {
        assert_eq!(
            date_range(day("2026-12-28"), day("2027-01-05")),
            "Dec 28, 2026 – Jan 4, 2027"
        );
    }

    #[test]
    fn a_one_day_bingo_shows_one_date() {
        assert_eq!(
            date_range(day("2027-03-01"), day("2027-03-02")),
            "Mar 1, 2027"
        );
    }
}
