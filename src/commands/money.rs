const UNITS: [(char, u64); 3] = [('b', 1_000_000_000), ('m', 1_000_000), ('k', 1_000)];
const MAX_FRACTION_DIGITS: usize = 9;

/// Formats an amount of gold pieces in full with thousands separators, like `5,000,000 gp`.
///
/// This is exact, so use it wherever the precise amount matters. For compact lists see
/// [`format_gp_short`].
pub fn format_gp(amount: i64) -> String {
    let digits = amount.unsigned_abs().to_string();
    let mut grouped = String::with_capacity(digits.len() + digits.len() / 3);
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            grouped.push(',');
        }
        grouped.push(digit);
    }

    let sign = if amount < 0 { "-" } else { "" };
    format!("{sign}{grouped} gp")
}

/// Formats an amount using the K, M and B abbreviations, like `2.5M gp`, without ever losing
/// precision.
///
/// The largest unit the amount reaches is used, and only if the amount shows exactly with at
/// most two decimal places. Anything else, such as 1,234,567, falls back to the full form from
/// [`format_gp`], so the text always means exactly the amount given.
pub fn format_gp_short(amount: i64) -> String {
    let magnitude = amount.unsigned_abs();

    for (suffix, unit) in UNITS {
        if magnitude < unit {
            continue;
        }

        let hundredth_of_unit = unit / 100;
        if !magnitude.is_multiple_of(hundredth_of_unit) {
            break;
        }

        let hundredths = magnitude / hundredth_of_unit;
        let whole = hundredths / 100;
        let fraction = match hundredths % 100 {
            0 => String::new(),
            tens if tens % 10 == 0 => format!(".{}", tens / 10),
            both => format!(".{both:02}"),
        };
        let sign = if amount < 0 { "-" } else { "" };
        return format!("{sign}{whole}{fraction}{} gp", suffix.to_ascii_uppercase());
    }

    format_gp(amount)
}

/// Reads an amount of gold pieces typed by a person, such as `50M`, `500k`, `1.5b`, `2,500,000`
/// or `5000000 gp`.
///
/// The suffixes are K (thousand), M (million) and B (billion), in either case. Commas,
/// underscores and spaces between digits are ignored, and a trailing `gp` is allowed. A decimal
/// point is only accepted together with a suffix, and the result must be a whole number of gp,
/// so `1.2345k` is refused and `1.5k` is 1,500. Arithmetic is exact, with no floating point.
/// The amount cannot be negative.
///
/// # Errors
/// Returns a message written for the user when the text is empty, is not an amount, is not a
/// whole number of gp, or is too large to store.
pub fn parse_gp(input: &str) -> Result<i64, String> {
    let shown = input.trim();
    let lowered = shown.to_ascii_lowercase();
    let text = lowered.strip_suffix("gp").unwrap_or(&lowered).trim();

    if text.is_empty() {
        return Err("Enter an amount such as 5m, 500k or 5000000.".to_string());
    }

    let (number, unit) = match text.chars().last().and_then(|last| {
        UNITS
            .iter()
            .find(|(suffix, _)| *suffix == last)
            .map(|(_, unit)| *unit)
    }) {
        Some(unit) => (text[..text.len() - 1].trim_end(), Some(unit)),
        None => (text, None),
    };

    let invalid = || {
        format!(
            "`{shown}` is not an amount of gp. Use a number with an optional k, m or b, like 500k, 1.5m or 2b."
        )
    };

    let cleaned: String = number
        .chars()
        .filter(|c| !matches!(c, ',' | '_' | ' '))
        .collect();
    let (whole_digits, fraction_digits) = match cleaned.split_once('.') {
        Some((whole, fraction)) => (whole, fraction),
        None => (cleaned.as_str(), ""),
    };

    let all_digits = |text: &str| text.chars().all(|c| c.is_ascii_digit());
    if !all_digits(whole_digits) || !all_digits(fraction_digits) {
        return Err(invalid());
    }
    if whole_digits.is_empty() && fraction_digits.is_empty() {
        return Err(invalid());
    }
    if cleaned.contains('.') && unit.is_none() {
        return Err(format!(
            "`{shown}` has a decimal point but no k, m or b. Write whole gp, like 1500000, or use a suffix, like 1.5m."
        ));
    }
    if fraction_digits.len() > MAX_FRACTION_DIGITS {
        return Err(format!("`{shown}` has too many decimal places."));
    }

    let unit = u128::from(unit.unwrap_or(1));
    let too_large = || format!("`{shown}` is too large an amount.");
    let whole: u128 = if whole_digits.is_empty() {
        0
    } else {
        whole_digits.parse().map_err(|_| too_large())?
    };
    let fraction: u128 = if fraction_digits.is_empty() {
        0
    } else {
        fraction_digits.parse().map_err(|_| invalid())?
    };

    let divisor = 10u128.pow(fraction_digits.len() as u32);
    let scaled_fraction = fraction * unit;
    if !scaled_fraction.is_multiple_of(divisor) {
        return Err(format!(
            "`{shown}` is not a whole number of gp. Give a whole amount, or fewer decimal places."
        ));
    }

    let total = whole
        .checked_mul(unit)
        .and_then(|whole_gp| whole_gp.checked_add(scaled_fraction / divisor))
        .ok_or_else(too_large)?;
    i64::try_from(total).map_err(|_| too_large())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn amounts_get_a_separator_every_three_digits() {
        assert_eq!(format_gp(0), "0 gp");
        assert_eq!(format_gp(999), "999 gp");
        assert_eq!(format_gp(1_000), "1,000 gp");
        assert_eq!(format_gp(5_000_000), "5,000,000 gp");
        assert_eq!(format_gp(2_147_483_647), "2,147,483,647 gp");
        assert_eq!(format_gp(123_456), "123,456 gp");
    }

    #[test]
    fn negative_amounts_keep_their_sign() {
        assert_eq!(format_gp(-1_500), "-1,500 gp");
    }

    #[test]
    fn suffixes_multiply_in_either_case() {
        assert_eq!(parse_gp("500k"), Ok(500_000));
        assert_eq!(parse_gp("500K"), Ok(500_000));
        assert_eq!(parse_gp("50m"), Ok(50_000_000));
        assert_eq!(parse_gp("50M"), Ok(50_000_000));
        assert_eq!(parse_gp("2b"), Ok(2_000_000_000));
        assert_eq!(parse_gp("2B"), Ok(2_000_000_000));
    }

    #[test]
    fn plain_numbers_and_separators_are_read_as_gp() {
        assert_eq!(parse_gp("5000000"), Ok(5_000_000));
        assert_eq!(parse_gp("5,000,000"), Ok(5_000_000));
        assert_eq!(parse_gp("5_000_000"), Ok(5_000_000));
        assert_eq!(parse_gp("0"), Ok(0));
        assert_eq!(parse_gp("  750  "), Ok(750));
    }

    #[test]
    fn a_trailing_gp_and_spaces_before_the_suffix_are_allowed() {
        assert_eq!(parse_gp("5m gp"), Ok(5_000_000));
        assert_eq!(parse_gp("5 m"), Ok(5_000_000));
        assert_eq!(parse_gp("5000 GP"), Ok(5_000));
    }

    #[test]
    fn decimals_with_a_suffix_are_exact() {
        assert_eq!(parse_gp("1.5m"), Ok(1_500_000));
        assert_eq!(parse_gp("2.25b"), Ok(2_250_000_000));
        assert_eq!(parse_gp("0.5k"), Ok(500));
        assert_eq!(parse_gp(".5m"), Ok(500_000));
        assert_eq!(parse_gp("1.500m"), Ok(1_500_000));
        assert_eq!(parse_gp("1.234567m"), Ok(1_234_567));
        assert_eq!(parse_gp("0.1m"), Ok(100_000));
    }

    #[test]
    fn an_amount_that_is_not_a_whole_number_of_gp_is_refused() {
        assert!(parse_gp("1.2345k").unwrap_err().contains("whole number"));
        assert!(parse_gp("0.0001k").unwrap_err().contains("whole number"));
        assert_eq!(parse_gp("1.2340k"), Ok(1_234));
    }

    #[test]
    fn a_decimal_point_needs_a_suffix() {
        assert!(parse_gp("1.5").unwrap_err().contains("decimal point"));
        assert!(parse_gp("1500.0").is_err());
    }

    #[test]
    fn text_that_is_not_an_amount_is_refused() {
        for bad in [
            "", "   ", "gp", "m", "k", "abc", "5x", "5mm", "1.2.3m", "-5m", "5m5", "$5", "5e6",
        ] {
            assert!(parse_gp(bad).is_err(), "{bad:?} should be refused");
        }
    }

    #[test]
    fn the_empty_message_gives_an_example() {
        assert!(parse_gp("").unwrap_err().contains("5m"));
    }

    #[test]
    fn amounts_beyond_what_can_be_stored_are_refused() {
        assert!(parse_gp("9223372036854775807").is_ok());
        assert!(
            parse_gp("9223372036854775808")
                .unwrap_err()
                .contains("too large")
        );
        assert!(
            parse_gp("99999999999999999999")
                .unwrap_err()
                .contains("too large")
        );
        assert!(parse_gp("9223372037b").unwrap_err().contains("too large"));
        assert!(
            parse_gp("1.1234567891m")
                .unwrap_err()
                .contains("decimal places")
        );
    }

    #[test]
    fn short_form_uses_the_largest_unit_that_shows_exactly() {
        assert_eq!(format_gp_short(500), "500 gp");
        assert_eq!(format_gp_short(1_000), "1K gp");
        assert_eq!(format_gp_short(500_000), "500K gp");
        assert_eq!(format_gp_short(1_250), "1.25K gp");
        assert_eq!(format_gp_short(1_500_000), "1.5M gp");
        assert_eq!(format_gp_short(50_000_000), "50M gp");
        assert_eq!(format_gp_short(2_250_000_000), "2.25B gp");
        assert_eq!(format_gp_short(1_000_000_000), "1B gp");
        assert_eq!(format_gp_short(0), "0 gp");
    }

    #[test]
    fn short_form_never_rounds() {
        assert_eq!(format_gp_short(1_234_567), "1,234,567 gp");
        assert_eq!(format_gp_short(1_234_500), "1,234,500 gp");
        assert_eq!(format_gp_short(1_001), "1,001 gp");
        assert_eq!(format_gp_short(1_000_001), "1,000,001 gp");
    }

    #[test]
    fn short_form_keeps_the_sign() {
        assert_eq!(format_gp_short(-1_500_000), "-1.5M gp");
        assert_eq!(format_gp_short(-1_234_567), "-1,234,567 gp");
    }

    #[test]
    fn what_the_short_form_prints_can_be_parsed_back_to_the_same_amount() {
        for amount in [
            0,
            7,
            999,
            1_000,
            1_250,
            12_340,
            500_000,
            1_500_000,
            7_000_000,
            2_250_000_000,
            1_234_567,
        ] {
            let text = format_gp_short(amount);
            let reparsed = if text.ends_with("gp") && !text.contains(['K', 'M', 'B']) {
                parse_gp(&text.replace(',', ""))
            } else {
                parse_gp(&text)
            };
            assert_eq!(reparsed, Ok(amount), "{text}");
        }
    }
}
