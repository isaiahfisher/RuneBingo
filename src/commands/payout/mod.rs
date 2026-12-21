mod text;

use chrono::{DateTime, Duration, Utc};
use poise::serenity_prelude as serenity;
use serenity::CreateEmbed;

use crate::commands::common::{
    MAX_EMBED_DESCRIPTION, author_id, autocomplete_bingo_name, bounded_list, find_bingo_or_reply,
    plural, reply_private,
};
use crate::commands::confirm::{Confirmation, confirm};
use crate::commands::help::group_help;
use crate::commands::money::format_gp;
use crate::commands::payout::text::{
    estimate_gold_lines, estimate_prize_lines, lottery_lines, lottery_prize, per_player_text,
    placed_lines, prize_lines, ticket_share,
};
use crate::db::bingos::{self, Bingo};
use crate::db::payouts::{self, LotteryDraw};
use crate::db::teams::{self, TeamMember};
use crate::db::{participants, scoring as score_data};
use crate::payout::lottery::{self, TeamPlayer, TeamTickets};
use crate::payout::{
    DrawUnit, MAX_LOTTERY_WINNERS, PayoutStyle, PlacedTeam, Prize, ordinal, placed_payouts, pot,
    split,
};
use crate::scoring::{self, Board, Standings};
use crate::state::{Context, Error};

/// How long after a bingo ends its lottery can be drawn, leaving time for the last polls and the
/// automatic claims.
pub const DRAW_AFTER_END: Duration = Duration::hours(1);

/// The longest item prize description.
const MAX_PRIZE_CHARS: usize = 200;

/// The payout styles offered in `/payout style`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, poise::ChoiceParameter)]
pub enum StyleChoice {
    #[name = "Winner take all"]
    WinnerTakeAll,
    #[name = "Top 3"]
    TopThree,
    #[name = "Lottery"]
    Lottery,
    #[name = "Item payout"]
    Items,
    #[name = "None"]
    Clear,
}

/// How a lottery draws, offered in `/payout style`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, poise::ChoiceParameter)]
pub enum DrawChoice {
    #[name = "Whole teams"]
    Teams,
    #[name = "Each player"]
    Players,
}

/// Builds the payout style from the options of `/payout style`, or explains what is wrong.
///
/// A lottery draws one whole team unless told otherwise. The lottery options are refused for any
/// other style rather than ignored.
pub fn style_from(
    choice: StyleChoice,
    winners: Option<i64>,
    draw: Option<DrawChoice>,
) -> Result<Option<PayoutStyle>, String> {
    if choice != StyleChoice::Lottery && (winners.is_some() || draw.is_some()) {
        return Err("`winners` and `draw` only apply to the Lottery style.".to_string());
    }
    Ok(match choice {
        StyleChoice::WinnerTakeAll => Some(PayoutStyle::WinnerTakeAll),
        StyleChoice::TopThree => Some(PayoutStyle::TopThree),
        StyleChoice::Items => Some(PayoutStyle::Items),
        StyleChoice::Clear => None,
        StyleChoice::Lottery => {
            let winners = winners.unwrap_or(1);
            if !(1..=MAX_LOTTERY_WINNERS).contains(&winners) {
                return Err(format!(
                    "A lottery draws between 1 and {MAX_LOTTERY_WINNERS} winners."
                ));
            }
            let unit = match draw.unwrap_or(DrawChoice::Teams) {
                DrawChoice::Teams => DrawUnit::Team,
                DrawChoice::Players => DrawUnit::Player,
            };
            Some(PayoutStyle::Lottery { winners, unit })
        }
    })
}

/// The refusal for changing the payout style once the bingo has started, or `None` while it may
/// change.
pub fn style_lock(bingo: &Bingo, now: DateTime<Utc>) -> Option<String> {
    (now >= bingo.starts_at).then(|| {
        format!(
            "**{}** has started, so its payout style is locked.",
            bingo.name
        )
    })
}

/// The refusal for changing item prizes, or `None` while they may change: the style must be
/// Item payout and the bingo must not have ended.
pub fn prize_refusal(
    bingo: &Bingo,
    style: Option<PayoutStyle>,
    now: DateTime<Utc>,
) -> Option<String> {
    if style != Some(PayoutStyle::Items) {
        return Some(format!(
            "**{}** does not use the Item payout style. Choose it with `/payout style` first.",
            bingo.name
        ));
    }
    (now >= bingo.ends_at).then(|| {
        format!(
            "**{}** has ended, so its prizes can no longer change.",
            bingo.name
        )
    })
}

/// The refusal for drawing the lottery, or `None` when it can be drawn: the bingo must use the
/// lottery, have ended at least [`DRAW_AFTER_END`] ago, and not have been drawn already.
pub fn draw_refusal(
    bingo: &Bingo,
    style: Option<PayoutStyle>,
    drawn: bool,
    now: DateTime<Utc>,
) -> Option<String> {
    if !matches!(style, Some(PayoutStyle::Lottery { .. })) {
        return Some(format!(
            "**{}** does not use the Lottery style.",
            bingo.name
        ));
    }
    if drawn {
        return Some(format!(
            "The lottery for **{}** has already been drawn. See `/payout standings`.",
            bingo.name
        ));
    }
    let from = bingo.ends_at + DRAW_AFTER_END;
    (now < from).then(|| {
        format!(
            "The lottery for **{}** can be drawn from <t:{}:F>, an hour after the bingo ends, once the last drops are in.",
            bingo.name,
            from.timestamp()
        )
    })
}

/// Checks an item prize description, trimming it.
pub fn clean_prize(prize: &str) -> Result<String, String> {
    let prize = prize.trim();
    if prize.is_empty() || prize.chars().count() > MAX_PRIZE_CHARS {
        return Err(format!(
            "A prize must be between 1 and {MAX_PRIZE_CHARS} characters."
        ));
    }
    Ok(prize.to_string())
}

/// The teams in standings order, each with its place and how many active players it has.
pub fn placed_teams(standings: &Standings, members: &[TeamMember]) -> Vec<PlacedTeam> {
    standings
        .teams
        .iter()
        .map(|standing| PlacedTeam {
            team_id: standing.team.id,
            name: standing.team.name.clone(),
            rank: standing.rank,
            players: members
                .iter()
                .filter(|member| member.team_id == standing.team.id && !member.removed)
                .count() as i64,
        })
        .collect()
}

/// Each team's lottery tickets, in standings order.
pub fn tickets_of(board: &Board, standings: &Standings) -> Vec<TeamTickets> {
    standings
        .teams
        .iter()
        .map(|standing| TeamTickets {
            team_id: standing.team.id,
            name: standing.team.name.clone(),
            tickets: lottery::team_tickets(board, &standing.progress),
        })
        .collect()
}

/// The active players on teams, who can be drawn one by one.
pub fn team_players(members: &[TeamMember]) -> Vec<TeamPlayer> {
    members
        .iter()
        .filter(|member| !member.removed)
        .map(|member| TeamPlayer {
            team_id: member.team_id,
            discord_id: member.discord_id,
        })
        .collect()
}

/// Everything a payout view needs about one bingo.
struct PayoutView {
    style: Option<PayoutStyle>,
    pot: i64,
    placed: Vec<PlacedTeam>,
    tickets: Vec<TeamTickets>,
    players: Vec<TeamPlayer>,
}

/// Loads the bingo's payout style, pot, standings, team sizes and lottery tickets.
async fn load_view(ctx: Context<'_>, bingo: &Bingo) -> Result<PayoutView, Error> {
    let pool = &ctx.data().db;
    let stats = bingos::stats(pool, bingo.id).await?;
    let input = score_data::load(pool, bingo).await?;
    let standings = scoring::score(&input);
    let team_ids: Vec<i64> = standings.teams.iter().map(|team| team.team.id).collect();
    let members = teams::members_of(pool, &team_ids).await?;
    Ok(PayoutView {
        style: payouts::style(pool, bingo.id).await?,
        pot: pot(stats.expected_fees, stats.donations),
        placed: placed_teams(&standings, &members),
        tickets: tickets_of(&input.board, &standings),
        players: team_players(&members),
    })
}

/// The opening lines of every payout view: the style and the pot.
fn view_header(style: PayoutStyle, pot: i64) -> String {
    format!(
        "**{}**: {}\n**Pot:** {} (entry fees of everyone signed up, plus donations)",
        style.title(),
        style.describe(),
        format_gp(pot)
    )
}

/// Sends a private embed of a header followed by lines, cut to fit Discord's limit.
async fn reply_lines(
    ctx: Context<'_>,
    title: String,
    header: String,
    lines: &[String],
) -> Result<(), Error> {
    let budget = MAX_EMBED_DESCRIPTION.saturating_sub(header.chars().count() + 2);
    let body = bounded_list(lines, budget);
    let description = if body.is_empty() {
        header
    } else {
        format!("{header}\n\n{body}")
    };
    ctx.send(
        poise::CreateReply::default()
            .embed(CreateEmbed::new().title(title).description(description))
            .ephemeral(true),
    )
    .await?;
    Ok(())
}

/// Set how a bingo's prize pool is paid out, and see what it pays.
///
/// `estimate` is open to everyone. The rest need Manage Server or a role named `bingo_admin`,
/// each carrying its own check because the group also holds a public command.
#[poise::command(
    slash_command,
    guild_only,
    subcommands(
        "style",
        "prize",
        "prize_remove",
        "estimate",
        "standings",
        "draw",
        "group_help"
    ),
    subcommand_required
)]
pub async fn payout(_ctx: Context<'_>) -> Result<(), Error> {
    Ok(())
}

/// Sets how a bingo's pot is paid out, before the bingo starts.
///
/// **Winner take all**: the winning team takes the whole pot, split evenly between its players.
/// **Top 3**: 1st place takes 50%, 2nd 30% and 3rd 20%, each split between the team's players.
/// **Lottery**: teams earn a ticket per completed tile, a bonus ticket per completed row and
/// column, and 5 for a blackout. An hour after the bingo ends, `/payout draw` draws `winners`
/// winners (default 1), who split the pot evenly. `draw` picks whether whole teams are drawn (a
/// team's share is split between its players) or each player is drawn on their own, holding as
/// many tickets as their team earned. **Item payout**: prizes such as cosmetics for each place,
/// set with `/payout prize`. **None** removes the style.
///
/// The pot is the entry fees of everyone signed up plus donations. Tied teams share the places
/// they cover. The style locks when the bingo starts. The reply is private.
#[poise::command(
    slash_command,
    guild_only,
    check = "crate::commands::access::bingo_admin"
)]
pub async fn style(
    ctx: Context<'_>,
    #[description = "The bingo"]
    #[autocomplete = "autocomplete_bingo_name"]
    bingo: String,
    #[description = "How the pot is paid out"] style: StyleChoice,
    #[description = "Lottery only: how many winners are drawn (default 1)"]
    #[min = 1]
    #[max = 25]
    winners: Option<i64>,
    #[description = "Lottery only: draw whole teams (default) or each player"] draw: Option<
        DrawChoice,
    >,
) -> Result<(), Error> {
    let Some(bingo) = find_bingo_or_reply(ctx, &bingo).await? else {
        return Ok(());
    };
    if let Some(refusal) = style_lock(&bingo, Utc::now()) {
        return reply_private(ctx, refusal).await;
    }
    let style = match style_from(style, winners, draw) {
        Ok(style) => style,
        Err(message) => return reply_private(ctx, message).await,
    };
    payouts::set_style(&ctx.data().db, bingo.id, style, author_id(ctx)?).await?;
    let text = match style {
        Some(style) => format!(
            "**{}** now pays out by **{}**: {}",
            bingo.name,
            style.title(),
            style.describe()
        ),
        None => format!("**{}** has no payout style now.", bingo.name),
    };
    reply_private(ctx, text).await
}

/// Sets the item prize for a place, for bingos using the Item payout style.
///
/// `prize` describes it, such as `Aurora dye`. By default each player on the team gets one; set
/// `per_player` to false for one prize the team shares. Setting a place again replaces its prize.
/// Prizes can change until the bingo ends. The reply is private.
#[poise::command(
    slash_command,
    guild_only,
    check = "crate::commands::access::bingo_admin"
)]
pub async fn prize(
    ctx: Context<'_>,
    #[description = "The bingo"]
    #[autocomplete = "autocomplete_bingo_name"]
    bingo: String,
    #[description = "The place, 1 for the winners"]
    #[min = 1]
    #[max = 25]
    place: i32,
    #[description = "The prize, such as Aurora dye"] prize: String,
    #[description = "Whether each player gets one (default yes)"] per_player: Option<bool>,
) -> Result<(), Error> {
    let Some(bingo) = find_bingo_or_reply(ctx, &bingo).await? else {
        return Ok(());
    };
    let pool = &ctx.data().db;
    let style = payouts::style(pool, bingo.id).await?;
    if let Some(refusal) = prize_refusal(&bingo, style, Utc::now()) {
        return reply_private(ctx, refusal).await;
    }
    let prize = match clean_prize(&prize) {
        Ok(prize) => Prize {
            place,
            prize,
            per_player: per_player.unwrap_or(true),
        },
        Err(message) => return reply_private(ctx, message).await,
    };
    payouts::set_prize(pool, bingo.id, &prize, author_id(ctx)?).await?;
    reply_private(
        ctx,
        format!(
            "{} place in **{}** wins {}.",
            ordinal(i64::from(place)),
            bingo.name,
            prize.describe()
        ),
    )
    .await
}

/// Removes the item prize for a place. The reply is private.
#[poise::command(
    slash_command,
    guild_only,
    check = "crate::commands::access::bingo_admin"
)]
pub async fn prize_remove(
    ctx: Context<'_>,
    #[description = "The bingo"]
    #[autocomplete = "autocomplete_bingo_name"]
    bingo: String,
    #[description = "The place whose prize to remove"]
    #[min = 1]
    #[max = 25]
    place: i32,
) -> Result<(), Error> {
    let Some(bingo) = find_bingo_or_reply(ctx, &bingo).await? else {
        return Ok(());
    };
    let pool = &ctx.data().db;
    let style = payouts::style(pool, bingo.id).await?;
    if let Some(refusal) = prize_refusal(&bingo, style, Utc::now()) {
        return reply_private(ctx, refusal).await;
    }
    let text = if payouts::remove_prize(pool, bingo.id, place).await? {
        format!(
            "Removed the {} place prize from **{}**.",
            ordinal(i64::from(place)),
            bingo.name
        )
    } else {
        format!(
            "**{}** has no {} place prize.",
            bingo.name,
            ordinal(i64::from(place))
        )
    };
    reply_private(ctx, text).await
}

/// The active player count of the caller's team, if they are on one.
async fn own_team(
    ctx: Context<'_>,
    bingo: &Bingo,
    placed: &[PlacedTeam],
) -> Result<Option<PlacedTeam>, Error> {
    let pool = &ctx.data().db;
    let Some(participant) = participants::find(pool, bingo.id, author_id(ctx)?).await? else {
        return Ok(None);
    };
    if participant.is_removed() {
        return Ok(None);
    }
    let team = teams::team_of(pool, participant.id).await?;
    Ok(team.and_then(|team| {
        placed
            .iter()
            .find(|placed| placed.team_id == team.id)
            .cloned()
    }))
}

/// Shows what you would win if your team won, under the bingo's payout style.
///
/// Gold amounts are split between the players on your team now, or the bingo's team size when you
/// are on no team. For a lottery it shows your tickets so far and what a draw would pay. The pot
/// is the entry fees of everyone signed up plus donations, so it changes as players join. The
/// reply is private.
#[poise::command(slash_command, guild_only)]
pub async fn estimate(
    ctx: Context<'_>,
    #[description = "The bingo"]
    #[autocomplete = "autocomplete_bingo_name"]
    bingo: String,
) -> Result<(), Error> {
    let Some(bingo) = find_bingo_or_reply(ctx, &bingo).await? else {
        return Ok(());
    };
    let view = load_view(ctx, &bingo).await?;
    let Some(style) = view.style else {
        return reply_private(ctx, format!("**{}** has no payout style yet.", bingo.name)).await;
    };
    let mine = own_team(ctx, &bingo, &view.placed).await?;
    let players = mine
        .as_ref()
        .map(|team| team.players)
        .or(bingo.team_size.map(i64::from));
    let whose = match (&mine, players) {
        (Some(team), _) => format!(
            "Your team, **{}**, has {} now.",
            team.name,
            plural(team.players, "player")
        ),
        (None, Some(size)) => format!("You are not on a team, so this uses a full team of {size}."),
        (None, None) => {
            "You are not on a team and teams have no size limit, so only team amounts are shown."
                .to_string()
        }
    };
    let lines = match style {
        PayoutStyle::WinnerTakeAll | PayoutStyle::TopThree => {
            estimate_gold_lines(view.pot, style.place_shares(), players)
        }
        PayoutStyle::Lottery { winners, unit } => {
            let prize = lottery_prize(view.pot, winners);
            let total: i64 = tickets_in_draw(unit, &view.tickets, &view.players);
            let tickets = mine
                .as_ref()
                .and_then(|team| view.tickets.iter().find(|t| t.team_id == team.team_id))
                .map_or(0, |team| team.tickets);
            let mut lines = vec![format!(
                "{} drawn when the bingo ends, each taking {}.",
                plural(winners, "winner"),
                format_gp(prize.each)
            )];
            lines.push(match unit {
                DrawUnit::Team => format!(
                    "Your team holds {}. If it is drawn: {}.",
                    ticket_share(tickets, total),
                    per_player_text(
                        split(prize.each, players.unwrap_or(0)),
                        players.unwrap_or(0)
                    )
                ),
                DrawUnit::Player => format!(
                    "You hold {}. If you are drawn you get {}.",
                    ticket_share(tickets, total),
                    format_gp(prize.each)
                ),
            });
            lines
        }
        PayoutStyle::Items => {
            let prizes = payouts::prizes(&ctx.data().db, bingo.id).await?;
            if prizes.is_empty() {
                vec!["No prizes have been set yet.".to_string()]
            } else {
                estimate_prize_lines(&prizes)
            }
        }
    };
    reply_lines(
        ctx,
        format!("Payout estimate · {}", bingo.name),
        format!("{}\n{whose}", view_header(style, view.pot)),
        &lines,
    )
    .await
}

/// Every ticket in the draw: each team's tickets, or each player's when players are drawn.
fn tickets_in_draw(unit: DrawUnit, tickets: &[TeamTickets], players: &[TeamPlayer]) -> i64 {
    lottery::entrants(unit, tickets, players)
        .iter()
        .map(|entrant| entrant.tickets)
        .sum()
}

/// The lines naming lottery winners and what each takes.
fn winner_lines(
    unit: DrawUnit,
    draw: &LotteryDraw,
    pot: i64,
    tickets: &[TeamTickets],
    placed: &[PlacedTeam],
) -> Vec<String> {
    let prize = lottery_prize(pot, draw.winners.len() as i64);
    draw.winners
        .iter()
        .enumerate()
        .map(|(index, id)| match unit {
            DrawUnit::Team => {
                let name = tickets
                    .iter()
                    .find(|team| team.team_id == *id)
                    .map_or("a deleted team", |team| team.name.as_str());
                let players = placed
                    .iter()
                    .find(|team| team.team_id == *id)
                    .map_or(0, |team| team.players);
                format!(
                    "{}. **{name}** · {}: {}",
                    index + 1,
                    format_gp(prize.each),
                    per_player_text(split(prize.each, players), players)
                )
            }
            DrawUnit::Player => format!("{}. <@{id}> · {}", index + 1, format_gp(prize.each)),
        })
        .collect()
}

/// Shows what each team would be paid if the bingo ended now, for admins.
///
/// Gold styles list each paid team by its current place, with its share split between its active
/// players. Tied teams share the places they cover. A lottery lists each team's tickets and
/// chance, or the winners once drawn. Item payout lists each prize and the teams in that place.
/// The reply is private.
#[poise::command(
    slash_command,
    guild_only,
    check = "crate::commands::access::bingo_admin"
)]
pub async fn standings(
    ctx: Context<'_>,
    #[description = "The bingo"]
    #[autocomplete = "autocomplete_bingo_name"]
    bingo: String,
) -> Result<(), Error> {
    let Some(bingo) = find_bingo_or_reply(ctx, &bingo).await? else {
        return Ok(());
    };
    let view = load_view(ctx, &bingo).await?;
    let Some(style) = view.style else {
        return reply_private(
            ctx,
            format!(
                "**{}** has no payout style yet. Set one with `/payout style`.",
                bingo.name
            ),
        )
        .await;
    };
    let pool = &ctx.data().db;
    let lines = match style {
        _ if view.placed.is_empty() => vec!["No teams yet.".to_string()],
        PayoutStyle::WinnerTakeAll | PayoutStyle::TopThree => placed_lines(&placed_payouts(
            view.pot,
            style.place_shares(),
            &view.placed,
        )),
        PayoutStyle::Lottery { winners, unit } => {
            match payouts::lottery_draw(pool, bingo.id).await? {
                Some(draw) => {
                    let mut lines = vec![format!(
                        "Drawn <t:{}:F> by <@{}>:",
                        draw.drawn_at.timestamp(),
                        draw.drawn_by
                    )];
                    lines.extend(winner_lines(
                        unit,
                        &draw,
                        view.pot,
                        &view.tickets,
                        &view.placed,
                    ));
                    lines
                }
                None => lottery_lines(
                    unit,
                    view.pot,
                    winners,
                    &view.tickets,
                    &view.placed,
                    &view.players,
                ),
            }
        }
        PayoutStyle::Items => {
            let prizes = payouts::prizes(pool, bingo.id).await?;
            if prizes.is_empty() {
                vec!["No prizes have been set yet. Add them with `/payout prize`.".to_string()]
            } else {
                prize_lines(&prizes, &view.placed)
            }
        }
    };
    reply_lines(
        ctx,
        format!("Payout standings · {}", bingo.name),
        view_header(style, view.pot),
        &lines,
    )
    .await
}

/// Draws the lottery winners, once, after you confirm.
///
/// Allowed from an hour after the bingo ends, so the last drops and automatic claims are in. The
/// winners are drawn at random with the operating system's secure generator, weighted by tickets,
/// and nobody is drawn twice. Entries without tickets cannot win. The draw is stored and cannot be
/// redone, and the winners are posted in the channel.
#[poise::command(
    slash_command,
    guild_only,
    check = "crate::commands::access::bingo_admin"
)]
pub async fn draw(
    ctx: Context<'_>,
    #[description = "The bingo"]
    #[autocomplete = "autocomplete_bingo_name"]
    bingo: String,
) -> Result<(), Error> {
    let Some(bingo) = find_bingo_or_reply(ctx, &bingo).await? else {
        return Ok(());
    };
    let pool = &ctx.data().db;
    let view = load_view(ctx, &bingo).await?;
    let drawn = payouts::lottery_draw(pool, bingo.id).await?.is_some();
    if let Some(refusal) = draw_refusal(&bingo, view.style, drawn, Utc::now()) {
        return reply_private(ctx, refusal).await;
    }
    let Some(PayoutStyle::Lottery { winners, unit }) = view.style else {
        return Ok(());
    };
    let entered = lottery::entrants(unit, &view.tickets, &view.players);
    if entered.is_empty() {
        return reply_private(ctx, "Nobody has any tickets, so there is nobody to draw.").await;
    }
    let confirmation = Confirmation {
        prompt: format!(
            "Draw {} for **{}** from {} with tickets? The result is final.",
            plural(winners, "winner"),
            bingo.name,
            plural(
                entered.len() as i64,
                match unit {
                    DrawUnit::Team => "team",
                    DrawUnit::Player => "player",
                }
            )
        ),
        confirm_label: "Draw",
        working: "Drawing...",
        unchanged: "Nothing was drawn.",
    };
    if !confirm(ctx, confirmation).await? {
        return Ok(());
    }
    let mut failure = None;
    let picked = lottery::draw(&entered, winners, |bound| {
        lottery::secure_below(bound).unwrap_or_else(|error| {
            failure.get_or_insert(error);
            0
        })
    });
    if let Some(error) = failure {
        return Err(error);
    }
    let result = LotteryDraw {
        winners: picked,
        drawn_at: Utc::now(),
        drawn_by: author_id(ctx)?,
    };
    if !payouts::record_draw(pool, bingo.id, &result).await? {
        return reply_private(
            ctx,
            "Someone else drew this lottery at the same moment. See `/payout standings`.",
        )
        .await;
    }
    let lines = winner_lines(unit, &result, view.pot, &view.tickets, &view.placed);
    ctx.say(format!(
        "The lottery for **{}** has been drawn! The pot of {} goes to:\n{}",
        bingo.name,
        format_gp(view.pot),
        lines.join("\n")
    ))
    .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::bingo;

    #[test]
    fn a_lottery_defaults_to_one_team_and_its_options_belong_only_to_it() {
        assert_eq!(
            style_from(StyleChoice::Lottery, None, None),
            Ok(Some(PayoutStyle::Lottery {
                winners: 1,
                unit: DrawUnit::Team
            }))
        );
        assert_eq!(
            style_from(StyleChoice::Lottery, Some(3), Some(DrawChoice::Players)),
            Ok(Some(PayoutStyle::Lottery {
                winners: 3,
                unit: DrawUnit::Player
            }))
        );
        assert!(style_from(StyleChoice::TopThree, Some(2), None).is_err());
        assert!(style_from(StyleChoice::Items, None, Some(DrawChoice::Teams)).is_err());
        assert!(style_from(StyleChoice::Lottery, Some(26), None).is_err());
        assert_eq!(style_from(StyleChoice::Clear, None, None), Ok(None));
    }

    #[test]
    fn the_style_locks_at_the_start() {
        let winter = bingo();

        assert!(style_lock(&winter, winter.starts_at - Duration::seconds(1)).is_none());
        assert!(style_lock(&winter, winter.starts_at).is_some());
    }

    #[test]
    fn prizes_need_the_item_style_and_lock_at_the_end() {
        let winter = bingo();
        let during = winter.starts_at;

        assert!(
            prize_refusal(&winter, Some(PayoutStyle::TopThree), during)
                .unwrap()
                .contains("Item payout")
        );
        assert!(prize_refusal(&winter, None, during).is_some());
        assert!(prize_refusal(&winter, Some(PayoutStyle::Items), during).is_none());
        assert!(prize_refusal(&winter, Some(PayoutStyle::Items), winter.ends_at).is_some());
    }

    #[test]
    fn the_draw_waits_an_hour_after_the_end_and_happens_once() {
        let winter = bingo();
        let lottery = Some(PayoutStyle::Lottery {
            winners: 1,
            unit: DrawUnit::Team,
        });
        let open = winter.ends_at + Duration::hours(1);

        assert!(draw_refusal(&winter, lottery, false, open - Duration::seconds(1)).is_some());
        assert!(draw_refusal(&winter, lottery, false, open).is_none());
        assert!(
            draw_refusal(&winter, lottery, true, open)
                .unwrap()
                .contains("already been drawn")
        );
        assert!(draw_refusal(&winter, Some(PayoutStyle::TopThree), false, open).is_some());
    }

    #[test]
    fn prizes_are_trimmed_and_limited() {
        assert_eq!(clean_prize("  Aurora dye "), Ok("Aurora dye".to_string()));
        assert!(clean_prize("   ").is_err());
        assert!(clean_prize(&"x".repeat(201)).is_err());
    }

    #[test]
    fn placed_teams_count_only_active_players() {
        let member = |team_id: i64, discord_id: i64, removed: bool| TeamMember {
            team_id,
            discord_id,
            runescape_name: None,
            removed,
        };
        let members = [
            member(1, 10, false),
            member(1, 11, true),
            member(2, 20, false),
        ];
        let standings = Standings {
            teams: vec![standing(1, "Red", 1), standing(2, "Blue", 2)],
            drop_tiles: Default::default(),
            banked: Vec::new(),
        };

        let placed = placed_teams(&standings, &members);

        assert_eq!(
            placed.iter().map(|team| team.players).collect::<Vec<_>>(),
            [1, 1]
        );
        assert_eq!(team_players(&members).len(), 2);
    }

    fn standing(id: i64, name: &str, rank: usize) -> crate::scoring::TeamStanding {
        crate::scoring::TeamStanding {
            team: crate::scoring::TeamInfo {
                id,
                name: name.to_string(),
            },
            rank,
            points: 0,
            tiles_done: 0,
            reached_at: None,
            progress: Vec::new(),
            awards: Vec::new(),
        }
    }

    #[test]
    fn winners_are_named_with_what_each_takes() {
        let draw = LotteryDraw {
            winners: vec![2, 1],
            drawn_at: crate::test_support::at("2027-01-04T00:00:00Z"),
            drawn_by: 99,
        };
        let tickets = [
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
        let placed = [
            PlacedTeam {
                team_id: 1,
                name: "Red".to_string(),
                rank: 1,
                players: 2,
            },
            PlacedTeam {
                team_id: 2,
                name: "Blue".to_string(),
                rank: 2,
                players: 1,
            },
        ];

        let teams = winner_lines(DrawUnit::Team, &draw, 10_000_000, &tickets, &placed);
        assert_eq!(
            teams[0],
            "1. **Blue** · 5,000,000 gp: 5,000,000 gp each for 1 player"
        );

        let players = winner_lines(DrawUnit::Player, &draw, 10_000_000, &tickets, &placed);
        assert_eq!(players[1], "2. <@1> · 5,000,000 gp");
    }
}
