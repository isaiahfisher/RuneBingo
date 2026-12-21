use chrono::Utc;

use crate::commands::common::{
    author_id, autocomplete_bingo_name, find_bingo_or_reply, reply_private,
};
use crate::db::bingos::Bingo;
use crate::db::rulesets::{self, AddOutcome};
use crate::scoring::rulesets::{DEFAULT_BONUS_POINTS, Ruleset, RulesetKind};
use crate::state::{Context, Error};

/// The rulesets offered as a choice in `/bingo ruleset`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, poise::ChoiceParameter)]
pub enum RulesetChoice {
    #[name = "Row bonus"]
    RowBonus,
    #[name = "Column bonus"]
    ColumnBonus,
    #[name = "Blackout bonus"]
    BlackoutBonus,
    #[name = "Drop counted only once"]
    DropCountedOnlyOnce,
    #[name = "Pets only on pet tiles"]
    PetsOnlyOnPetTiles,
}

impl From<RulesetChoice> for RulesetKind {
    fn from(choice: RulesetChoice) -> Self {
        match choice {
            RulesetChoice::RowBonus => RulesetKind::RowBonus,
            RulesetChoice::ColumnBonus => RulesetKind::ColumnBonus,
            RulesetChoice::BlackoutBonus => RulesetKind::BlackoutBonus,
            RulesetChoice::DropCountedOnlyOnce => RulesetKind::DropCountedOnlyOnce,
            RulesetChoice::PetsOnlyOnPetTiles => RulesetKind::PetsOnlyOnPetTiles,
        }
    }
}

/// The refusal for changing rulesets once a bingo has started, or `None` while it may change.
pub fn locked_message(bingo: &Bingo, now: chrono::DateTime<Utc>) -> Option<String> {
    (now >= bingo.starts_at).then(|| {
        format!(
            "**{}** has started, so its rulesets are locked and cannot change.",
            bingo.name
        )
    })
}

/// Builds the ruleset to add from the choice and the points given, or explains what is wrong.
///
/// A bonus without points gets [`DEFAULT_BONUS_POINTS`]. Points given to a ruleset that takes none
/// are refused rather than ignored.
pub fn ruleset_from(kind: RulesetKind, points: Option<i64>) -> Result<Ruleset, String> {
    match (kind.has_points(), points) {
        (false, Some(_)) => Err(format!("**{}** takes no points.", kind.title())),
        (true, points) => Ok(kind.with_points(points.unwrap_or(DEFAULT_BONUS_POINTS))),
        (false, None) => Ok(kind.with_points(0)),
    }
}

/// One line per ruleset: its name and what it does.
pub fn ruleset_lines(rulesets: &[Ruleset]) -> String {
    if rulesets.is_empty() {
        return "None. Every completed tile is worth 1 point.".to_string();
    }
    rulesets
        .iter()
        .map(|ruleset| format!("**{}**: {}", ruleset.kind().title(), ruleset.describe()))
        .collect::<Vec<_>>()
        .join("\n")
}

/// Switch scoring rulesets on or off for a bingo, or see which are on.
///
/// `list` is open to everyone. `add` and `remove` need Manage Server or a role named
/// `bingo_admin`, each carrying its own check because the group also holds a public command.
#[poise::command(
    slash_command,
    guild_only,
    subcommands("add", "remove", "list"),
    subcommand_required
)]
pub async fn ruleset(_ctx: Context<'_>) -> Result<(), Error> {
    Ok(())
}

/// Switches a scoring ruleset on for a bingo that has not started yet.
///
/// Rulesets combine freely. Adding one that is already on replaces its points. A bonus without
/// `points` is worth 1. Rulesets lock once the bingo starts. The reply is private.
#[poise::command(
    slash_command,
    guild_only,
    check = "crate::commands::access::bingo_admin"
)]
pub async fn add(
    ctx: Context<'_>,
    #[description = "The bingo"]
    #[autocomplete = "autocomplete_bingo_name"]
    bingo: String,
    #[description = "The ruleset to switch on"] ruleset: RulesetChoice,
    #[description = "Bonus points it gives (default 1, bonuses only)"]
    #[min = 1]
    #[max = 100000]
    points: Option<i64>,
) -> Result<(), Error> {
    let Some(bingo) = find_bingo_or_reply(ctx, &bingo).await? else {
        return Ok(());
    };
    if let Some(message) = locked_message(&bingo, Utc::now()) {
        return reply_private(ctx, message).await;
    }
    let ruleset = match ruleset_from(ruleset.into(), points) {
        Ok(ruleset) => ruleset,
        Err(message) => return reply_private(ctx, message).await,
    };
    let outcome = rulesets::add(&ctx.data().db, bingo.id, ruleset, author_id(ctx)?).await?;
    let verb = match outcome {
        AddOutcome::Added => "Switched on",
        AddOutcome::Updated => "Updated",
    };
    reply_private(
        ctx,
        format!(
            "{verb} **{}** for **{}**: {}.",
            ruleset.kind().title(),
            bingo.name,
            ruleset.describe()
        ),
    )
    .await
}

/// Switches a scoring ruleset off for a bingo that has not started yet. The reply is private.
#[poise::command(
    slash_command,
    guild_only,
    check = "crate::commands::access::bingo_admin"
)]
pub async fn remove(
    ctx: Context<'_>,
    #[description = "The bingo"]
    #[autocomplete = "autocomplete_bingo_name"]
    bingo: String,
    #[description = "The ruleset to switch off"] ruleset: RulesetChoice,
) -> Result<(), Error> {
    let Some(bingo) = find_bingo_or_reply(ctx, &bingo).await? else {
        return Ok(());
    };
    if let Some(message) = locked_message(&bingo, Utc::now()) {
        return reply_private(ctx, message).await;
    }
    let kind = RulesetKind::from(ruleset);
    let text = if rulesets::remove(&ctx.data().db, bingo.id, kind).await? {
        format!("Switched off **{}** for **{}**.", kind.title(), bingo.name)
    } else {
        format!(
            "**{}** was not on for **{}**. Nothing was changed.",
            kind.title(),
            bingo.name
        )
    };
    reply_private(ctx, text).await
}

/// Shows which scoring rulesets a bingo uses. The reply is private.
#[poise::command(slash_command, guild_only)]
pub async fn list(
    ctx: Context<'_>,
    #[description = "The bingo"]
    #[autocomplete = "autocomplete_bingo_name"]
    bingo: String,
) -> Result<(), Error> {
    let Some(bingo) = find_bingo_or_reply(ctx, &bingo).await? else {
        return Ok(());
    };
    let active = rulesets::list(&ctx.data().db, bingo.id).await?;
    reply_private(
        ctx,
        format!(
            "Rulesets for **{}**:\n{}",
            bingo.name,
            ruleset_lines(&active)
        ),
    )
    .await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::bingo;

    #[test]
    fn rulesets_lock_from_the_start_of_the_bingo() {
        let bingo = bingo();

        assert!(locked_message(&bingo, bingo.starts_at - chrono::Duration::seconds(1)).is_none());
        assert!(
            locked_message(&bingo, bingo.starts_at)
                .unwrap()
                .contains("locked")
        );
    }

    #[test]
    fn a_bonus_defaults_to_one_point_and_the_claim_rule_takes_none() {
        assert_eq!(
            ruleset_from(RulesetKind::RowBonus, None),
            Ok(Ruleset::RowBonus { points: 1 })
        );
        assert_eq!(
            ruleset_from(RulesetKind::BlackoutBonus, Some(10)),
            Ok(Ruleset::BlackoutBonus { points: 10 })
        );
        assert_eq!(
            ruleset_from(RulesetKind::DropCountedOnlyOnce, None),
            Ok(Ruleset::DropCountedOnlyOnce)
        );
        assert_eq!(
            ruleset_from(RulesetKind::PetsOnlyOnPetTiles, None),
            Ok(Ruleset::PetsOnlyOnPetTiles)
        );
        assert!(
            ruleset_from(RulesetKind::PetsOnlyOnPetTiles, Some(1))
                .unwrap_err()
                .contains("takes no points")
        );
        assert!(
            ruleset_from(RulesetKind::DropCountedOnlyOnce, Some(2))
                .unwrap_err()
                .contains("takes no points")
        );
    }

    #[test]
    fn the_list_names_each_ruleset_or_says_there_are_none() {
        assert!(ruleset_lines(&[]).starts_with("None."));
        let text = ruleset_lines(&[
            Ruleset::ColumnBonus { points: 2 },
            Ruleset::DropCountedOnlyOnce,
        ]);
        assert!(text.contains("**Column bonus**: 2 bonus points for each column"));
        assert!(text.contains("**Drop counted only once**"));
    }
}
