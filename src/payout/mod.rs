pub mod lottery;

use anyhow::{Context, Result, bail};

/// How a lottery draws its winners: whole teams, or players one by one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DrawUnit {
    Team,
    Player,
}

impl DrawUnit {
    /// The value stored in the lottery's settings.
    pub fn as_str(self) -> &'static str {
        match self {
            DrawUnit::Team => "team",
            DrawUnit::Player => "player",
        }
    }

    /// Reads a stored draw unit.
    fn from_stored(value: &str) -> Option<Self> {
        [DrawUnit::Team, DrawUnit::Player]
            .into_iter()
            .find(|unit| unit.as_str() == value)
    }
}

/// How a bingo's prize pool is paid out. A bingo has at most one.
///
/// Stored in `bingo_rulesets` as one of the `payout_` kinds with a JSON object of settings, which
/// only the lottery uses.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PayoutStyle {
    WinnerTakeAll,
    TopThree,
    Lottery { winners: i64, unit: DrawUnit },
    Items,
}

/// The most winners a lottery can draw.
pub const MAX_LOTTERY_WINNERS: i64 = 25;

impl PayoutStyle {
    /// The value stored in the `kind` column.
    pub fn kind(self) -> &'static str {
        match self {
            PayoutStyle::WinnerTakeAll => "payout_winner_take_all",
            PayoutStyle::TopThree => "payout_top_three",
            PayoutStyle::Lottery { .. } => "payout_lottery",
            PayoutStyle::Items => "payout_items",
        }
    }

    /// The JSON object stored in the `settings` column.
    pub fn settings_json(self) -> String {
        match self {
            PayoutStyle::Lottery { winners, unit } => {
                serde_json::json!({ "winners": winners, "unit": unit.as_str() }).to_string()
            }
            _ => "{}".to_string(),
        }
    }

    /// Reads a stored payout style from its `kind` and `settings`.
    ///
    /// # Errors
    /// Returns an error if the kind is not a payout style or the lottery settings are unreadable.
    pub fn from_stored(kind: &str, settings: &str) -> Result<Self> {
        Ok(match kind {
            "payout_winner_take_all" => PayoutStyle::WinnerTakeAll,
            "payout_top_three" => PayoutStyle::TopThree,
            "payout_items" => PayoutStyle::Items,
            "payout_lottery" => {
                let settings: serde_json::Value =
                    serde_json::from_str(settings).context("the lottery settings are not JSON")?;
                let winners = settings
                    .get("winners")
                    .and_then(serde_json::Value::as_i64)
                    .context("the lottery settings have no number of winners")?;
                let unit = settings
                    .get("unit")
                    .and_then(serde_json::Value::as_str)
                    .and_then(DrawUnit::from_stored)
                    .context("the lottery settings have no draw unit")?;
                PayoutStyle::Lottery { winners, unit }
            }
            other => bail!("{other:?} is not a payout style"),
        })
    }

    /// The style's name as players read it.
    pub fn title(self) -> &'static str {
        match self {
            PayoutStyle::WinnerTakeAll => "Winner take all",
            PayoutStyle::TopThree => "Top 3",
            PayoutStyle::Lottery { .. } => "Lottery",
            PayoutStyle::Items => "Item payout",
        }
    }

    /// What the style does, in one line for players.
    pub fn describe(self) -> String {
        match self {
            PayoutStyle::WinnerTakeAll => {
                "The winning team takes the whole pot, split evenly between its players.".to_string()
            }
            PayoutStyle::TopThree => "1st place takes 50% of the pot, 2nd 30% and 3rd 20%, each split evenly between the team's players.".to_string(),
            PayoutStyle::Lottery { winners, unit } => {
                let drawn = match (unit, winners) {
                    (DrawUnit::Team, 1) => "1 team is drawn and splits the pot between its players".to_string(),
                    (DrawUnit::Team, n) => format!("{n} teams are drawn; each takes an even share of the pot, split between its players"),
                    (DrawUnit::Player, 1) => "1 player is drawn and takes the pot".to_string(),
                    (DrawUnit::Player, n) => format!("{n} players are drawn and split the pot evenly"),
                };
                format!(
                    "Teams earn a ticket for each completed tile, a bonus ticket for each completed row and column, and {} for a blackout. When the bingo ends, {drawn}.",
                    lottery::BLACKOUT_TICKETS
                ) + match unit {
                    DrawUnit::Team => "",
                    DrawUnit::Player => " Each player holds as many tickets as their team earned.",
                }
            }
            PayoutStyle::Items => "Prizes such as cosmetics are set for each place with `/payout prize`.".to_string(),
        }
    }

    /// The percentage of the pot each place takes, best place first, for the styles that pay
    /// places in gold.
    pub fn place_shares(self) -> &'static [i64] {
        match self {
            PayoutStyle::WinnerTakeAll => &[100],
            PayoutStyle::TopThree => &[50, 30, 20],
            PayoutStyle::Lottery { .. } | PayoutStyle::Items => &[],
        }
    }
}

/// The prize pool: every entry fee owed by the players signed up, plus every donation.
pub fn pot(expected_fees: i64, donations: i64) -> i64 {
    expected_fees.saturating_add(donations)
}

/// An amount shared evenly: what each gets and the gold left over that cannot be split.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Split {
    pub each: i64,
    pub leftover: i64,
}

/// Splits an amount evenly between `ways` people, rounding down. With nobody to share it,
/// everything is left over.
pub fn split(amount: i64, ways: i64) -> Split {
    if ways <= 0 {
        return Split {
            each: 0,
            leftover: amount,
        };
    }
    Split {
        each: amount / ways,
        leftover: amount % ways,
    }
}

/// A team's percentage of the pot: `percent` of `pot`, rounded down.
pub fn percent_of(pot: i64, percent: i64) -> i64 {
    (i128::from(pot) * i128::from(percent) / 100) as i64
}

/// A team as payouts see it: its place in the standings and how many active players it has.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlacedTeam {
    pub team_id: i64,
    pub name: String,
    pub rank: usize,
    pub players: i64,
}

/// What one team is paid under a style that pays places in gold.
///
/// `percent` is the team's share of the pot, which for tied teams is an even part of the places
/// they share. `per_player` splits the team's amount between its players.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TeamPayout {
    pub team: PlacedTeam,
    pub tied: bool,
    pub percent_hundredths: i64,
    pub amount: i64,
    pub per_player: Split,
}

/// Pays the places of `shares` to the teams by rank.
///
/// `teams` must be in standings order. Teams that share a rank take the places they cover
/// together and split those places' shares evenly, so two teams tied for 1st under Top 3 each
/// take 40%. Teams placed past the paid places get nothing and are left out.
pub fn placed_payouts(pot: i64, shares: &[i64], teams: &[PlacedTeam]) -> Vec<TeamPayout> {
    let mut paid = Vec::new();
    let mut start = 0;
    for group in teams.chunk_by(|a, b| a.rank == b.rank) {
        let covered: i64 = shares.iter().skip(start).take(group.len()).sum();
        start += group.len();
        if covered == 0 {
            continue;
        }
        let ways = group.len() as i64;
        let group_amount = percent_of(pot, covered);
        for team in group {
            let amount = group_amount / ways;
            paid.push(TeamPayout {
                team: team.clone(),
                tied: ways > 1,
                percent_hundredths: covered * 100 / ways,
                amount,
                per_player: split(amount, team.players),
            });
        }
    }
    paid
}

/// An item prize for one place.
#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct Prize {
    pub place: i32,
    pub prize: String,
    pub per_player: bool,
}

impl Prize {
    /// The prize as players read it, saying whether each player gets one.
    pub fn describe(&self) -> String {
        if self.per_player {
            format!("{} for each player", self.prize)
        } else {
            format!("{} for the team", self.prize)
        }
    }
}

/// A place written as players say it: 1st, 2nd, 3rd, 4th, 11th, 21st.
pub fn ordinal(place: i64) -> String {
    let suffix = match (place % 10, place % 100) {
        (_, 11..=13) => "th",
        (1, _) => "st",
        (2, _) => "nd",
        (3, _) => "rd",
        _ => "th",
    };
    format!("{place}{suffix}")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn team(id: i64, rank: usize, players: i64) -> PlacedTeam {
        PlacedTeam {
            team_id: id,
            name: format!("T{id}"),
            rank,
            players,
        }
    }

    #[test]
    fn every_style_reads_back_as_stored() {
        for style in [
            PayoutStyle::WinnerTakeAll,
            PayoutStyle::TopThree,
            PayoutStyle::Items,
            PayoutStyle::Lottery {
                winners: 3,
                unit: DrawUnit::Player,
            },
            PayoutStyle::Lottery {
                winners: 1,
                unit: DrawUnit::Team,
            },
        ] {
            assert_eq!(
                PayoutStyle::from_stored(style.kind(), &style.settings_json()).unwrap(),
                style
            );
        }
        assert!(PayoutStyle::from_stored("row_bonus", "{}").is_err());
        assert!(PayoutStyle::from_stored("payout_lottery", "{}").is_err());
    }

    #[test]
    fn the_pot_is_expected_fees_plus_donations() {
        assert_eq!(pot(40_000_000, 5_000_000), 45_000_000);
    }

    #[test]
    fn splits_round_down_and_report_the_leftover() {
        assert_eq!(
            split(10_000_000, 3),
            Split {
                each: 3_333_333,
                leftover: 1
            }
        );
        assert_eq!(
            split(500, 0),
            Split {
                each: 0,
                leftover: 500
            }
        );
    }

    #[test]
    fn winner_take_all_pays_first_place_split_between_its_players() {
        let paid = placed_payouts(
            10_000_000,
            PayoutStyle::WinnerTakeAll.place_shares(),
            &[team(1, 1, 4), team(2, 2, 5)],
        );

        assert_eq!(paid.len(), 1);
        assert_eq!(paid[0].amount, 10_000_000);
        assert_eq!(
            paid[0].per_player,
            Split {
                each: 2_500_000,
                leftover: 0
            }
        );
    }

    #[test]
    fn top_three_pays_fifty_thirty_twenty() {
        let paid = placed_payouts(
            100_000_000,
            PayoutStyle::TopThree.place_shares(),
            &[team(1, 1, 5), team(2, 2, 4), team(3, 3, 2), team(4, 4, 5)],
        );

        let amounts: Vec<i64> = paid.iter().map(|payout| payout.amount).collect();
        assert_eq!(amounts, [50_000_000, 30_000_000, 20_000_000]);
        assert_eq!(paid[0].per_player.each, 10_000_000);
        assert_eq!(paid[1].per_player.each, 7_500_000);
        assert_eq!(paid[2].per_player.each, 10_000_000);
    }

    #[test]
    fn tied_teams_split_the_places_they_share() {
        let paid = placed_payouts(
            100_000_000,
            PayoutStyle::TopThree.place_shares(),
            &[team(1, 1, 5), team(2, 1, 5), team(3, 3, 5), team(4, 4, 5)],
        );

        assert_eq!(paid.len(), 3);
        assert!(paid[0].tied && paid[1].tied && !paid[2].tied);
        assert_eq!((paid[0].amount, paid[1].amount), (40_000_000, 40_000_000));
        assert_eq!(paid[0].percent_hundredths, 4000);
        assert_eq!(paid[2].amount, 20_000_000);
    }

    #[test]
    fn a_tie_across_the_last_paid_place_shares_only_what_is_left() {
        let paid = placed_payouts(
            100_000_000,
            PayoutStyle::TopThree.place_shares(),
            &[team(1, 1, 1), team(2, 2, 1), team(3, 3, 1), team(4, 3, 1)],
        );

        assert_eq!(paid.len(), 4);
        assert_eq!((paid[2].amount, paid[3].amount), (10_000_000, 10_000_000));
    }

    #[test]
    fn places_read_as_ordinals() {
        let read: Vec<String> = [1, 2, 3, 4, 11, 12, 13, 21, 22, 23].map(ordinal).to_vec();
        assert_eq!(
            read,
            [
                "1st", "2nd", "3rd", "4th", "11th", "12th", "13th", "21st", "22nd", "23rd"
            ]
        );
    }

    #[test]
    fn a_prize_says_whether_each_player_gets_one() {
        let prize = Prize {
            place: 1,
            prize: "Aurora dye".to_string(),
            per_player: true,
        };
        assert_eq!(prize.describe(), "Aurora dye for each player");
        let shared = Prize {
            per_player: false,
            ..prize
        };
        assert_eq!(shared.describe(), "Aurora dye for the team");
    }
}
