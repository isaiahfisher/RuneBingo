use crate::commands::money::format_gp;
use crate::db::bingos::Bingo;
use crate::db::status::Status;

/// The word shown for a status.
pub(crate) fn status_label(status: Status) -> &'static str {
    match status {
        Status::Running => "Running",
        Status::Upcoming => "Upcoming",
        Status::Ended => "Ended",
    }
}

/// The entry fees as shown to players, or nothing when both are zero.
pub(crate) fn fee_summary(member_fee: i64, guest_fee: i64) -> Option<String> {
    if member_fee == 0 && guest_fee == 0 {
        return None;
    }
    Some(format!(
        "Clan member: {} · Guest: {}",
        format_gp(member_fee),
        format_gp(guest_fee)
    ))
}

/// The public announcement posted when a bingo has been created.
pub(crate) fn created_message(bingo: &Bingo) -> String {
    let fees = fee_summary(bingo.member_fee, bingo.guest_fee)
        .map(|fees| format!("\nEntry fee: {fees}."))
        .unwrap_or_default();
    let teams = bingo
        .team_size
        .map(|size| format!("\nTeams hold up to {size} players."))
        .unwrap_or_default();
    format!(
        "Created **{}**: {} rows x {} columns.\nStarts <t:{}:F> and ends <t:{}:F>.{fees}{teams}",
        bingo.name,
        bingo.board_rows,
        bingo.board_columns,
        bingo.starts_at.timestamp(),
        bingo.ends_at.timestamp(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_fee_summary_is_hidden_for_a_free_bingo() {
        assert_eq!(fee_summary(0, 0), None);
        assert_eq!(
            fee_summary(2_000_000, 5_000_000).unwrap(),
            "Clan member: 2,000,000 gp · Guest: 5,000,000 gp"
        );
    }

    #[test]
    fn the_announcement_mentions_the_team_size_only_when_there_is_one() {
        let mut created = crate::test_support::bingo();

        assert!(!created_message(&created).contains("Teams hold"));
        created.team_size = Some(4);
        assert!(created_message(&created).ends_with("\nTeams hold up to 4 players."));
    }

    #[test]
    fn the_announcement_lists_the_fees_when_there_are_any() {
        let mut created = crate::test_support::bingo();
        created.member_fee = 2_000_000;

        assert!(created_message(&created).contains("\nEntry fee: Clan member: 2,000,000 gp"));
    }
}
