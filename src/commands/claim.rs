use chrono::{DateTime, Utc};
use poise::serenity_prelude as serenity;
use serenity::{
    AutocompleteChoice, CreateAutocompleteResponse, ResolvedOption, ResolvedValue, Unresolved,
};

use crate::commands::common::{
    AUTOCOMPLETE_LIMIT, author_id, autocomplete_bingo_name, db_id, find_bingo_or_reply,
    guild_id_of, reply_private, truncate_label,
};
use crate::commands::help::group_help;
use crate::commands::team::string_option;
use crate::commands::tile::messages::cell_label;
use crate::db::bingos::{self, Bingo};
use crate::db::{claims, participants, scoring as score_data};
use crate::scoring::claims::FINALIZE_AFTER_END;
use crate::scoring::{self, BoardTile, RecordedDrop, ScoringInput, Standings};
use crate::state::{Context, Error};

/// Why a claim cannot be made, written for the person claiming.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ClaimRefusal {
    RulesetOff,
    Closed,
    NotBanked,
    NotTheirs,
    WrongTile,
}

impl ClaimRefusal {
    /// The reply for this refusal.
    pub fn message(&self, bingo_name: &str) -> String {
        match self {
            ClaimRefusal::RulesetOff => format!(
                "**{bingo_name}** does not use the Drop counted only once ruleset, so every drop already counts for each tile it fits."
            ),
            ClaimRefusal::Closed => format!(
                "Claiming has closed for **{bingo_name}**. Banked drops were claimed automatically when it ended."
            ),
            ClaimRefusal::NotBanked => {
                "That drop is not waiting for a claim. Pick one from the suggestions.".to_string()
            }
            ClaimRefusal::NotTheirs => {
                "That drop belongs to someone else. Pick one from the suggestions.".to_string()
            }
            ClaimRefusal::WrongTile => {
                "That drop does not fit that tile. Pick a tile from the suggestions.".to_string()
            }
        }
    }
}

/// Whether claiming has closed: from [`FINALIZE_AFTER_END`] after the bingo ends, the bot claims
/// every banked drop itself.
pub fn claiming_closed(bingo: &Bingo, now: DateTime<Utc>) -> bool {
    now >= bingo.ends_at + FINALIZE_AFTER_END
}

/// Checks a claim of drop `drop_id` for tile `tile_id` by the sign-up `participant_id`.
///
/// The drop must be banked, belong to that sign-up and fit the tile.
pub fn check_claim(
    input: &ScoringInput,
    standings: &Standings,
    participant_id: i64,
    drop_id: i64,
    tile_id: i64,
) -> Result<(), ClaimRefusal> {
    if !input.counts_drops_once() {
        return Err(ClaimRefusal::RulesetOff);
    }
    let Some(drop) = input
        .drops
        .iter()
        .find(|drop| drop.id == drop_id && standings.banked.contains(&drop.id))
    else {
        return Err(ClaimRefusal::NotBanked);
    };
    if drop.participant_id != participant_id {
        return Err(ClaimRefusal::NotTheirs);
    }
    if !input.board.tiles_for(drop.item_id).contains(&tile_id) {
        return Err(ClaimRefusal::WrongTile);
    }
    Ok(())
}

/// A drop as a suggestion reads it, such as `Armadyl hilt · 18 Dec 13:30 UTC`.
pub fn drop_label(drop: &RecordedDrop) -> String {
    format!(
        "{} · {}",
        drop.item_name,
        drop.occurred_at.format("%d %b %H:%M UTC")
    )
}

/// A tile as a suggestion reads it, such as `R1 C3 · GWD1 Hilts`.
pub fn tile_label(tile: &BoardTile) -> String {
    format!(
        "{} · {}",
        cell_label(tile.tile.row, tile.tile.column),
        tile.tile.name()
    )
}

/// The banked drops of one sign-up, oldest first.
pub fn banked_drops<'a>(
    input: &'a ScoringInput,
    standings: &Standings,
    participant_id: i64,
) -> Vec<&'a RecordedDrop> {
    let mut drops: Vec<&RecordedDrop> = input
        .drops
        .iter()
        .filter(|drop| drop.participant_id == participant_id && standings.banked.contains(&drop.id))
        .collect();
    drops.sort_by_key(|drop| (drop.occurred_at, drop.id));
    drops
}

/// Finds the Discord user id picked in a user option, resolved or not, looking inside
/// subcommands too.
fn user_option(options: &[ResolvedOption<'_>], name: &str) -> Option<u64> {
    for option in options {
        match &option.value {
            ResolvedValue::User(user, _) if option.name == name => return Some(user.id.get()),
            ResolvedValue::Unresolved(Unresolved::User(id)) if option.name == name => {
                return Some(id.get());
            }
            ResolvedValue::SubCommand(inner) | ResolvedValue::SubCommandGroup(inner) => {
                if let Some(found) = user_option(inner, name) {
                    return Some(found);
                }
            }
            _ => {}
        }
    }
    None
}

/// What an autocomplete handler needs: the chosen bingo scored, and the claimant's sign-up id.
async fn autocomplete_context(
    ctx: Context<'_>,
) -> Option<(ScoringInput, Standings, i64, Vec<ResolvedOption<'_>>)> {
    let poise::Context::Application(app) = ctx else {
        return None;
    };
    let options = app.interaction.data.options();
    let bingo_name = string_option(&options, "bingo")?;
    let pool = &ctx.data().db;
    let bingo = bingos::find_by_name(pool, guild_id_of(ctx).ok()?, &bingo_name)
        .await
        .ok()??;
    let discord_id = match user_option(&options, "player") {
        Some(id) => i64::try_from(id).ok()?,
        None => author_id(ctx).ok()?,
    };
    let participant = participants::find(pool, bingo.id, discord_id)
        .await
        .ok()??;
    let input = score_data::load(pool, &bingo).await.ok()?;
    let standings = scoring::score(&input);
    Some((input, standings, participant.id, options))
}

/// Suggests the claimant's banked drops, oldest first, filtered by what has been typed.
async fn autocomplete_drop(ctx: Context<'_>, partial: &str) -> CreateAutocompleteResponse {
    let Some((input, standings, participant_id, _)) = autocomplete_context(ctx).await else {
        return CreateAutocompleteResponse::new();
    };
    let typed = partial.to_lowercase();
    let choices = banked_drops(&input, &standings, participant_id)
        .into_iter()
        .map(|drop| (drop_label(drop), drop.id.to_string()))
        .filter(|(label, _)| label.to_lowercase().contains(&typed))
        .take(AUTOCOMPLETE_LIMIT as usize)
        .map(|(label, value)| AutocompleteChoice::new(truncate_label(&label), value))
        .collect();
    CreateAutocompleteResponse::new().set_choices(choices)
}

/// Suggests the tiles the chosen drop fits, in board order.
async fn autocomplete_tile(ctx: Context<'_>, partial: &str) -> CreateAutocompleteResponse {
    let Some((input, _, _, options)) = autocomplete_context(ctx).await else {
        return CreateAutocompleteResponse::new();
    };
    let Some(drop) = string_option(&options, "drop")
        .and_then(|value| value.parse::<i64>().ok())
        .and_then(|id| input.drops.iter().find(|drop| drop.id == id))
    else {
        return CreateAutocompleteResponse::new();
    };
    let fits = input.board.tiles_for(drop.item_id);
    let typed = partial.to_lowercase();
    let choices = input
        .board
        .tiles
        .iter()
        .filter(|tile| fits.contains(&tile.tile.id))
        .map(|tile| (tile_label(tile), tile.tile.id.to_string()))
        .filter(|(label, _)| label.to_lowercase().contains(&typed))
        .take(AUTOCOMPLETE_LIMIT as usize)
        .map(|(label, value)| AutocompleteChoice::new(truncate_label(&label), value))
        .collect();
    CreateAutocompleteResponse::new().set_choices(choices)
}

/// Work with recorded drops: claim yours, or add and remove them by hand as an admin.
#[poise::command(
    slash_command,
    guild_only,
    rename = "drop",
    subcommands(
        "claim",
        "crate::commands::drop_admin::add",
        "crate::commands::drop_admin::remove",
        "group_help"
    ),
    subcommand_required
)]
pub async fn drop_command(_ctx: Context<'_>) -> Result<(), Error> {
    Ok(())
}

/// Chooses the one tile a banked drop counts for, when a drop fits more than one tile.
///
/// Only in bingos with the Drop counted only once ruleset. A claim can never be changed. Bingo
/// admins can claim for a `player`. A drop useful for only one tile is claimed automatically, and
/// once the bingo ends every banked drop is. The reply is private.
#[poise::command(slash_command, guild_only)]
pub async fn claim(
    ctx: Context<'_>,
    #[description = "The bingo"]
    #[autocomplete = "autocomplete_bingo_name"]
    bingo: String,
    #[description = "The banked drop to claim"]
    #[autocomplete = "autocomplete_drop"]
    drop: String,
    #[description = "The tile it should count for"]
    #[autocomplete = "autocomplete_tile"]
    tile: String,
    #[description = "Claim for this player instead (bingo admins only)"] player: Option<
        serenity::User,
    >,
) -> Result<(), Error> {
    let Some(bingo) = find_bingo_or_reply(ctx, &bingo).await? else {
        return Ok(());
    };
    let claimer = author_id(ctx)?;
    let discord_id = match &player {
        Some(user) if db_id(user.id)? != claimer => {
            if !crate::commands::access::bingo_admin(ctx).await? {
                return Ok(());
            }
            db_id(user.id)?
        }
        _ => claimer,
    };
    let pool = &ctx.data().db;
    let Some(participant) = participants::find(pool, bingo.id, discord_id).await? else {
        return reply_private(
            ctx,
            format!("<@{discord_id}> has not joined **{}**.", bingo.name),
        )
        .await;
    };
    if claiming_closed(&bingo, Utc::now()) {
        return reply_private(ctx, ClaimRefusal::Closed.message(&bingo.name)).await;
    }
    let (Ok(drop_id), Ok(tile_id)) = (drop.trim().parse::<i64>(), tile.trim().parse::<i64>())
    else {
        return reply_private(ctx, "Pick the drop and the tile from the suggestions.").await;
    };

    let input = score_data::load(pool, &bingo).await?;
    let standings = scoring::score(&input);
    if let Err(refusal) = check_claim(&input, &standings, participant.id, drop_id, tile_id) {
        return reply_private(ctx, refusal.message(&bingo.name)).await;
    }
    let stored = claims::insert(pool, &[(drop_id, tile_id)], Some(claimer)).await?;
    if stored == 0 {
        return reply_private(ctx, ClaimRefusal::NotBanked.message(&bingo.name)).await;
    }

    let drop = input.drops.iter().find(|drop| drop.id == drop_id);
    let tile = input
        .board
        .tiles
        .iter()
        .find(|tile| tile.tile.id == tile_id);
    let text = match (drop, tile) {
        (Some(drop), Some(tile)) => format!(
            "Claimed **{}** for **{}** in **{}**. A claim cannot be changed.",
            drop_label(drop),
            tile_label(tile),
            bingo.name
        ),
        _ => format!("Claimed the drop in **{}**.", bingo.name),
    };
    reply_private(ctx, text).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::count_mode::CountMode;
    use crate::db::tiles::{Target, Tile};
    use crate::scoring::rulesets::Ruleset;
    use crate::scoring::{Board, TeamInfo};

    fn board_tile(id: i64, column: i32, items: &[i64]) -> BoardTile {
        BoardTile {
            tile: Tile {
                id,
                row: 0,
                column,
                target: Target::Item {
                    id: items[0],
                    name: format!("Tile {id}"),
                },
                count_mode: CountMode::Total,
                required_count: 1,
                label: None,
                detail: None,
                art: None,
            },
            items: items.iter().copied().collect(),
        }
    }

    fn input(rulesets: Vec<Ruleset>) -> ScoringInput {
        let drop = |id: i64, participant_id: i64, item_id: i64| RecordedDrop {
            id,
            participant_id,
            player: "A".to_string(),
            team_id: Some(1),
            item_id,
            item_name: "Armadyl hilt".to_string(),
            occurred_at: "2026-12-18T13:30:00Z".parse().unwrap(),
            added_by: None,
        };
        ScoringInput {
            board: Board {
                rows: 1,
                columns: 3,
                tiles: vec![
                    board_tile(1, 0, &[100]),
                    board_tile(2, 1, &[100, 101]),
                    board_tile(3, 2, &[102]),
                ],
            },
            teams: vec![TeamInfo {
                id: 1,
                name: "Red".to_string(),
            }],
            drops: vec![drop(10, 5, 100), drop(11, 5, 102), drop(12, 6, 100)],
            rulesets,
            claims: Default::default(),
        }
    }

    #[test]
    fn a_banked_drop_of_your_own_can_be_claimed_for_a_tile_it_fits() {
        let scoring = input(vec![Ruleset::DropCountedOnlyOnce]);
        let standings = scoring::score(&scoring);

        assert_eq!(check_claim(&scoring, &standings, 5, 10, 2), Ok(()));
        assert_eq!(
            check_claim(&scoring, &standings, 5, 10, 3),
            Err(ClaimRefusal::WrongTile)
        );
        assert_eq!(
            check_claim(&scoring, &standings, 5, 11, 3),
            Err(ClaimRefusal::NotBanked)
        );
        assert_eq!(
            check_claim(&scoring, &standings, 5, 12, 1),
            Err(ClaimRefusal::NotTheirs)
        );
    }

    #[test]
    fn claiming_needs_the_ruleset() {
        let scoring = input(Vec::new());
        let standings = scoring::score(&scoring);

        assert_eq!(
            check_claim(&scoring, &standings, 5, 10, 2),
            Err(ClaimRefusal::RulesetOff)
        );
    }

    #[test]
    fn only_your_banked_drops_are_offered_oldest_first() {
        let scoring = input(vec![Ruleset::DropCountedOnlyOnce]);
        let standings = scoring::score(&scoring);

        let offered: Vec<i64> = banked_drops(&scoring, &standings, 5)
            .iter()
            .map(|drop| drop.id)
            .collect();

        assert_eq!(offered, [10]);
        assert_eq!(
            drop_label(&scoring.drops[0]),
            "Armadyl hilt · 18 Dec 13:30 UTC"
        );
        assert_eq!(tile_label(&scoring.board.tiles[1]), "R1 C2 · Tile 2");
    }

    #[test]
    fn claiming_closes_twenty_minutes_after_the_end() {
        let bingo = crate::test_support::bingo();

        assert!(!claiming_closed(
            &bingo,
            bingo.ends_at + chrono::Duration::minutes(19)
        ));
        assert!(claiming_closed(
            &bingo,
            bingo.ends_at + chrono::Duration::minutes(20)
        ));
    }
}
