use crate::commands::common::plural;
use crate::commands::money::format_gp;
use crate::payout::lottery::{TeamPlayer, TeamTickets};
use crate::payout::{DrawUnit, PlacedTeam, Prize, Split, TeamPayout, ordinal, percent_of, split};

/// A percentage given in hundredths of a percent, without needless decimals: `50%`, `33.33%`.
pub fn percent_text(hundredths: i64) -> String {
    let (whole, fraction) = (hundredths / 100, hundredths % 100);
    match fraction {
        0 => format!("{whole}%"),
        tenths if tenths % 10 == 0 => format!("{whole}.{}%", tenths / 10),
        _ => format!("{whole}.{fraction:02}%"),
    }
}

/// How a share of gold reads for its players: `2,000,000 gp each for 5 players`, plus any gold
/// left over that cannot be split.
pub fn per_player_text(per_player: Split, players: i64) -> String {
    if players <= 0 {
        return "no players on the team to share it".to_string();
    }
    let mut text = format!(
        "{} each for {}",
        format_gp(per_player.each),
        plural(players, "player")
    );
    if per_player.leftover > 0 {
        text.push_str(&format!(" ({} left over)", format_gp(per_player.leftover)));
    }
    text
}

/// One line per paid team under a style that pays places in gold, in standings order.
pub fn placed_lines(payouts: &[TeamPayout]) -> Vec<String> {
    payouts
        .iter()
        .map(|payout| {
            let tied = if payout.tied { " (tied)" } else { "" };
            format!(
                "**{}**{tied} · {} · {} · {}: {}",
                ordinal(payout.team.rank as i64),
                payout.team.name,
                percent_text(payout.percent_hundredths),
                format_gp(payout.amount),
                per_player_text(payout.per_player, payout.team.players)
            )
        })
        .collect()
}

/// What each paid place would give a team, best place first, split between `players` when the
/// team size is known.
pub fn estimate_gold_lines(pot: i64, shares: &[i64], players: Option<i64>) -> Vec<String> {
    shares
        .iter()
        .enumerate()
        .map(|(index, percent)| {
            let amount = percent_of(pot, *percent);
            let each = players
                .map(|players| format!(", {}", per_player_text(split(amount, players), players)))
                .unwrap_or_default();
            format!(
                "**{}** ({percent}%): {} for the team{each}",
                ordinal(index as i64 + 1),
                format_gp(amount)
            )
        })
        .collect()
}

/// The share of the pot each lottery winner takes.
pub fn lottery_prize(pot: i64, winners: i64) -> Split {
    split(pot, winners)
}

/// A count of tickets as a share of all tickets in the draw, such as `12 tickets (40%)`.
pub fn ticket_share(tickets: i64, total: i64) -> String {
    let share = if total > 0 {
        percent_text(tickets * 10_000 / total)
    } else {
        "0%".to_string()
    };
    format!("{} ({share})", plural(tickets, "ticket"))
}

/// One line per team for the lottery: its tickets and what a draw would pay it or its players.
///
/// When teams are drawn, a team's share of all tickets is its chance in each draw. When players
/// are drawn, each active player holds the team's tickets, so the team's share counts every
/// player's tickets.
pub fn lottery_lines(
    unit: DrawUnit,
    pot: i64,
    winners: i64,
    teams: &[TeamTickets],
    placed: &[PlacedTeam],
    players: &[TeamPlayer],
) -> Vec<String> {
    let prize = lottery_prize(pot, winners);
    let players_on = |team_id: i64| {
        placed
            .iter()
            .find(|team| team.team_id == team_id)
            .map_or(0, |team| team.players)
    };
    let held = |team: &TeamTickets| match unit {
        DrawUnit::Team => team.tickets,
        DrawUnit::Player => {
            team.tickets
                * players
                    .iter()
                    .filter(|player| player.team_id == team.team_id)
                    .count() as i64
        }
    };
    let total: i64 = teams.iter().map(held).sum();
    teams
        .iter()
        .map(|team| match unit {
            DrawUnit::Team => format!(
                "**{}** · {} · if drawn: {}",
                team.name,
                ticket_share(team.tickets, total),
                per_player_text(
                    split(prize.each, players_on(team.team_id)),
                    players_on(team.team_id)
                )
            ),
            DrawUnit::Player => format!(
                "**{}** · {} per player, {} in all for {}",
                team.name,
                plural(team.tickets, "ticket"),
                ticket_share(held(team), total),
                plural(players_on(team.team_id), "player")
            ),
        })
        .collect()
}

/// One line per item prize, naming the teams currently in that place.
pub fn prize_lines(prizes: &[Prize], placed: &[PlacedTeam]) -> Vec<String> {
    prizes
        .iter()
        .map(|prize| {
            let holders: Vec<String> = placed
                .iter()
                .filter(|team| team.rank == prize.place as usize)
                .map(|team| format!("{} ({})", team.name, plural(team.players, "player")))
                .collect();
            let now = if holders.is_empty() {
                "nobody yet".to_string()
            } else {
                holders.join(", ")
            };
            format!(
                "**{}** · {} · now: {now}",
                ordinal(i64::from(prize.place)),
                prize.describe()
            )
        })
        .collect()
}

/// One line per item prize, for players reading what each place wins.
pub fn estimate_prize_lines(prizes: &[Prize]) -> Vec<String> {
    prizes
        .iter()
        .map(|prize| {
            format!(
                "**{}** · {}",
                ordinal(i64::from(prize.place)),
                prize.describe()
            )
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn placed(id: i64, name: &str, rank: usize, players: i64) -> PlacedTeam {
        PlacedTeam {
            team_id: id,
            name: name.to_string(),
            rank,
            players,
        }
    }

    #[test]
    fn percentages_drop_needless_decimals() {
        assert_eq!(percent_text(5000), "50%");
        assert_eq!(percent_text(3333), "33.33%");
        assert_eq!(percent_text(1250), "12.5%");
    }

    #[test]
    fn a_share_names_each_players_part_and_the_leftover() {
        assert_eq!(
            per_player_text(split(10_000_000, 3), 3),
            "3,333,333 gp each for 3 players (1 gp left over)"
        );
        assert_eq!(
            per_player_text(split(10, 0), 0),
            "no players on the team to share it"
        );
    }

    #[test]
    fn the_estimate_shows_every_paid_place() {
        let lines = estimate_gold_lines(100_000_000, &[50, 30, 20], Some(5));

        assert_eq!(lines.len(), 3);
        assert_eq!(
            lines[0],
            "**1st** (50%): 50,000,000 gp for the team, 10,000,000 gp each for 5 players"
        );
        assert!(lines[2].starts_with("**3rd** (20%): 20,000,000 gp"));
        assert_eq!(
            estimate_gold_lines(100_000_000, &[100], None),
            ["**1st** (100%): 100,000,000 gp for the team"]
        );
    }

    #[test]
    fn placed_lines_mark_ties() {
        let payouts = crate::payout::placed_payouts(
            100_000_000,
            &[50, 30, 20],
            &[placed(1, "Red", 1, 5), placed(2, "Blue", 1, 4)],
        );

        let lines = placed_lines(&payouts);

        assert_eq!(
            lines[0],
            "**1st** (tied) · Red · 40% · 40,000,000 gp: 8,000,000 gp each for 5 players"
        );
        assert!(lines[1].contains("Blue · 40%"));
    }

    #[test]
    fn team_draws_show_each_teams_chance_and_payout() {
        let teams = [
            TeamTickets {
                team_id: 1,
                name: "Red".to_string(),
                tickets: 3,
            },
            TeamTickets {
                team_id: 2,
                name: "Blue".to_string(),
                tickets: 1,
            },
        ];
        let placed = [placed(1, "Red", 1, 2), placed(2, "Blue", 2, 1)];

        let lines = lottery_lines(DrawUnit::Team, 10_000_000, 1, &teams, &placed, &[]);

        assert_eq!(
            lines[0],
            "**Red** · 3 tickets (75%) · if drawn: 5,000,000 gp each for 2 players"
        );
        assert!(lines[1].contains("1 ticket (25%)"));
    }

    #[test]
    fn player_draws_count_every_players_tickets() {
        let teams = [
            TeamTickets {
                team_id: 1,
                name: "Red".to_string(),
                tickets: 3,
            },
            TeamTickets {
                team_id: 2,
                name: "Blue".to_string(),
                tickets: 2,
            },
        ];
        let placed = [placed(1, "Red", 1, 2), placed(2, "Blue", 2, 1)];
        let players = [
            TeamPlayer {
                team_id: 1,
                discord_id: 10,
            },
            TeamPlayer {
                team_id: 1,
                discord_id: 11,
            },
            TeamPlayer {
                team_id: 2,
                discord_id: 20,
            },
        ];

        let lines = lottery_lines(DrawUnit::Player, 10_000_000, 2, &teams, &placed, &players);

        assert_eq!(
            lines[0],
            "**Red** · 3 tickets per player, 6 tickets (75%) in all for 2 players"
        );
    }

    #[test]
    fn prize_lines_name_who_holds_each_place() {
        let prizes = [
            Prize {
                place: 1,
                prize: "Aurora dye".to_string(),
                per_player: true,
            },
            Prize {
                place: 3,
                prize: "Ice dye".to_string(),
                per_player: false,
            },
        ];
        let placed = [placed(1, "Red", 1, 5), placed(2, "Blue", 2, 4)];

        let lines = prize_lines(&prizes, &placed);

        assert_eq!(
            lines[0],
            "**1st** · Aurora dye for each player · now: Red (5 players)"
        );
        assert_eq!(lines[1], "**3rd** · Ice dye for the team · now: nobody yet");
        assert_eq!(
            estimate_prize_lines(&prizes)[0],
            "**1st** · Aurora dye for each player"
        );
    }
}
