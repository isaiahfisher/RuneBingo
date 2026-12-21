use std::time::Duration;

use chrono::{DateTime, NaiveDateTime, Utc};
use poise::serenity_prelude as serenity;
use serenity::{
    ComponentInteractionCollector, ComponentInteractionDataKind, CreateActionRow,
    CreateInteractionResponse, CreateInteractionResponseMessage, CreateSelectMenu,
    CreateSelectMenuKind, CreateSelectMenuOption,
};

use crate::commands::common::{
    author_id, autocomplete_bingo_name, autocomplete_item_name, find_bingo_or_reply,
    find_participant_or_reply, plural, reply_private, truncate_label,
};
use crate::commands::confirm::{Confirmation, confirm};
use crate::commands::tile::messages::cell_label;
use crate::db::bingos::{Bingo, CountingWindow};
use crate::db::drops::{self, StoredDrop};
use crate::db::items::{self, Item};
use crate::db::participants::Participant;
use crate::db::scoring as score_data;
use crate::state::{Context, Error};

/// The most drops one `/drop add` can store.
pub const MAX_MANUAL_COUNT: i64 = 1000;

/// The most drops offered at once by `/drop remove`, Discord's limit for one menu.
const MENU_SIZE: i64 = 25;

const MENU_ID: &str = "drop-remove-menu";
const MENU_TIMEOUT: Duration = Duration::from_secs(120);

/// Reads a moment typed as `YYYY-MM-DD HH:MM` in UTC.
pub fn parse_moment(input: &str) -> Result<DateTime<Utc>, String> {
    NaiveDateTime::parse_from_str(input.trim(), "%Y-%m-%d %H:%M")
        .map(|moment| moment.and_utc())
        .map_err(|_| {
            format!(
                "`{}` is not a time. Use YYYY-MM-DD HH:MM in UTC, like 2026-12-05 18:30.",
                input.trim()
            )
        })
}

/// The moments to store `count` drops of one item at, starting at `when`, or why they cannot be
/// stored.
///
/// Drops of the same item at the same moment are one drop to the database, so each extra drop is
/// a millisecond later. The drop must not be in the future, and every moment must fall in the
/// player's counting window, or the drop would never score.
pub fn manual_drop_times(
    window: CountingWindow,
    when: DateTime<Utc>,
    count: i64,
    now: DateTime<Utc>,
) -> Result<Vec<DateTime<Utc>>, String> {
    if !(1..=MAX_MANUAL_COUNT).contains(&count) {
        return Err(format!(
            "The count must be between 1 and {MAX_MANUAL_COUNT}."
        ));
    }
    if when > now {
        return Err("The drop's time is in the future.".to_string());
    }
    let times: Vec<DateTime<Utc>> = (0..count)
        .map(|index| when + chrono::Duration::milliseconds(index))
        .collect();
    if !times.iter().all(|moment| window.contains(*moment)) {
        return Err(format!(
            "That time is outside the period this player's drops count, <t:{}:f> to <t:{}:f>, so the drop would never score.",
            window.starts_at.timestamp(),
            window.ends_at.timestamp()
        ));
    }
    Ok(times)
}

/// The player's counting window in their bingo.
fn window_of(bingo: &Bingo, participant: &Participant) -> CountingWindow {
    CountingWindow::for_participant(
        bingo.starts_at,
        bingo.ends_at,
        participant.created_at,
        participant.rejoined_at,
        participant.removed_at,
    )
}

/// The question asked before drops are added, saying which cells they fit.
pub fn add_prompt(
    who: &str,
    item: &str,
    count: i64,
    when: DateTime<Utc>,
    cells: &[String],
) -> String {
    let fits = if cells.is_empty() {
        "It fits no tile on the board, so it will not score.".to_string()
    } else {
        format!("It fits {}.", cells.join(", "))
    };
    format!(
        "Add {count} × **{item}** for {who} at <t:{}:f>? {fits}",
        when.timestamp()
    )
}

/// The reply once drops were added, noting any that were already stored.
pub fn added_message(who: &str, item: &str, count: i64, added: u64) -> String {
    let mut text = format!(
        "Added {} of **{item}** for {who}.",
        plural(added as i64, "drop")
    );
    let skipped = count - added as i64;
    if skipped > 0 {
        text.push_str(&format!(
            " {} at the same time {} already recorded and {} skipped.",
            plural(skipped, "drop"),
            if skipped == 1 { "was" } else { "were" },
            if skipped == 1 { "was" } else { "were" }
        ));
    }
    text
}

/// How a drop is offered in the removal menu: what, when, and who recorded it.
pub fn drop_option(drop: &StoredDrop) -> (String, String) {
    let label = truncate_label(&format!(
        "{} · {}",
        drop.item_name,
        drop.occurred_at.format("%d %b %Y %H:%M UTC")
    ));
    let source = if drop.added_by.is_some() {
        "Added by an admin"
    } else {
        "Found in the Adventurer's Log"
    };
    (label, source.to_string())
}

/// Finds an item by name, or tells the admin privately there is none.
async fn find_item_or_reply(ctx: Context<'_>, name: &str) -> Result<Option<Item>, Error> {
    let found = items::find_by_name(&ctx.data().db, name).await?;
    if found.is_none() {
        reply_private(
            ctx,
            format!(
                "No item is called **{}**. Pick one from the suggestions.",
                name.trim()
            ),
        )
        .await?;
    }
    Ok(found)
}

/// Records drops for a player by hand, after you confirm, for drops the Adventurer's Log missed.
///
/// The Adventurer's Log only lists some drops, and a hidden profile or an outage can miss others.
/// The drop counts like any other, for the team the player is on. `count` adds several of the
/// same item at once, and `when` is the time of the drop in UTC, as `YYYY-MM-DD HH:MM`, defaulting
/// to now. It must fall while the player's drops count: from when they joined (or the bingo
/// started) to the end of the bingo or their removal. `/bingo drops` marks drops added this way
/// with the admin who added them. The reply is private.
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
    #[description = "The player who got the drop"] player: serenity::User,
    #[description = "The item"]
    #[autocomplete = "autocomplete_item_name"]
    item: String,
    #[description = "How many of the item (default 1)"]
    #[min = 1]
    #[max = 1000]
    count: Option<i64>,
    #[description = "When it dropped, as YYYY-MM-DD HH:MM in UTC (default now)"] when: Option<
        String,
    >,
) -> Result<(), Error> {
    let Some(bingo) = find_bingo_or_reply(ctx, &bingo).await? else {
        return Ok(());
    };
    let Some(participant) = find_participant_or_reply(ctx, &bingo, &player).await? else {
        return Ok(());
    };
    let Some(item) = find_item_or_reply(ctx, &item).await? else {
        return Ok(());
    };
    let now = Utc::now();
    let when = match when.as_deref().map(parse_moment).transpose() {
        Ok(when) => when.unwrap_or(now),
        Err(message) => return reply_private(ctx, message).await,
    };
    let count = count.unwrap_or(1);
    let times = match manual_drop_times(window_of(&bingo, &participant), when, count, now) {
        Ok(times) => times,
        Err(message) => return reply_private(ctx, message).await,
    };

    let pool = &ctx.data().db;
    let board = score_data::load(pool, &bingo).await?.board;
    let fitting = board.tiles_for(item.id);
    let cells: Vec<String> = board
        .tiles
        .iter()
        .filter(|tile| fitting.contains(&tile.tile.id))
        .map(|tile| cell_label(tile.tile.row, tile.tile.column))
        .collect();
    let who = format!("<@{}>", participant.discord_id);
    let confirmation = Confirmation {
        prompt: add_prompt(&who, &item.name, count, when, &cells),
        confirm_label: "Add",
        working: "Adding...",
        unchanged: "No drops were added.",
    };
    if !confirm(ctx, confirmation).await? {
        return Ok(());
    }
    let added = drops::add_manual(pool, participant.id, item.id, &times, author_id(ctx)?).await?;
    reply_private(ctx, added_message(&who, &item.name, count, added)).await
}

/// Removes a player's recorded drops, picked from a menu, after you confirm.
///
/// Use it for a drop that was matched wrongly or added by mistake. The menu lists the player's 25
/// most recent drops, or only those of `item`, and you can pick several. Removed drops stop
/// counting straight away, and the bot will not record the same drop again from the Adventurer's
/// Log. They stay stored, so nothing is lost. The reply is private.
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
    #[description = "The player whose drop to remove"] player: serenity::User,
    #[description = "Only list drops of this item"]
    #[autocomplete = "autocomplete_item_name"]
    item: Option<String>,
) -> Result<(), Error> {
    let Some(bingo) = find_bingo_or_reply(ctx, &bingo).await? else {
        return Ok(());
    };
    let Some(participant) = find_participant_or_reply(ctx, &bingo, &player).await? else {
        return Ok(());
    };
    let item_id = match item {
        Some(name) => match find_item_or_reply(ctx, &name).await? {
            Some(item) => Some(item.id),
            None => return Ok(()),
        },
        None => None,
    };
    let pool = &ctx.data().db;
    let who = format!("<@{}>", participant.discord_id);
    let listed = drops::recent_for_participant(pool, participant.id, item_id, MENU_SIZE).await?;
    if listed.is_empty() {
        return reply_private(ctx, format!("{who} has no recorded drops to remove.")).await;
    }

    let Some(chosen) = pick_drops(ctx, &who, &listed).await? else {
        return Ok(());
    };
    let names: Vec<String> = listed
        .iter()
        .filter(|drop| chosen.contains(&drop.id))
        .map(|drop| drop_option(drop).0)
        .collect();
    let confirmation = Confirmation {
        prompt: format!(
            "Remove {} from {who}? They will stop counting.\n{}",
            plural(names.len() as i64, "drop"),
            names.join("\n")
        ),
        confirm_label: "Remove",
        working: "Removing...",
        unchanged: "No drops were removed.",
    };
    if !confirm(ctx, confirmation).await? {
        return Ok(());
    }
    let removed = drops::remove(pool, participant.id, &chosen, author_id(ctx)?, Utc::now()).await?;
    reply_private(
        ctx,
        format!(
            "Removed {} from {who} in **{}**.",
            plural(removed as i64, "drop"),
            bingo.name
        ),
    )
    .await
}

/// Shows a menu of drops and returns the ids picked, or `None` when the admin let it time out.
async fn pick_drops(
    ctx: Context<'_>,
    who: &str,
    listed: &[StoredDrop],
) -> Result<Option<Vec<i64>>, Error> {
    let options = listed
        .iter()
        .map(|drop| {
            let (label, description) = drop_option(drop);
            CreateSelectMenuOption::new(label, drop.id.to_string()).description(description)
        })
        .collect();
    let menu = CreateSelectMenu::new(MENU_ID, CreateSelectMenuKind::String { options })
        .placeholder("Pick the drops to remove")
        .min_values(1)
        .max_values(listed.len() as u8);
    let handle = ctx
        .send(
            poise::CreateReply::default()
                .content(format!("Which of {who}'s drops should be removed?"))
                .components(vec![CreateActionRow::SelectMenu(menu)])
                .ephemeral(true),
        )
        .await?;
    let message_id = handle.message().await?.id;
    let press = ComponentInteractionCollector::new(ctx)
        .message_id(message_id)
        .author_id(ctx.author().id)
        .timeout(MENU_TIMEOUT)
        .await;
    let Some(press) = press else {
        handle
            .edit(
                ctx,
                poise::CreateReply::default()
                    .content("Timed out. No drops were removed.")
                    .components(Vec::new()),
            )
            .await?;
        return Ok(None);
    };
    let chosen: Vec<i64> = match &press.data.kind {
        ComponentInteractionDataKind::StringSelect { values } => values
            .iter()
            .filter_map(|value| value.parse().ok())
            .collect(),
        _ => Vec::new(),
    };
    press
        .create_response(
            ctx,
            CreateInteractionResponse::UpdateMessage(
                CreateInteractionResponseMessage::new()
                    .content(format!("Picked {}.", plural(chosen.len() as i64, "drop")))
                    .components(Vec::new()),
            ),
        )
        .await?;
    Ok(Some(chosen))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::at;

    fn window() -> CountingWindow {
        CountingWindow {
            starts_at: at("2026-12-03T00:00:00Z"),
            ends_at: at("2027-01-03T00:00:00Z"),
        }
    }

    #[test]
    fn a_moment_is_read_as_utc() {
        assert_eq!(
            parse_moment(" 2026-12-05 18:30 "),
            Ok(at("2026-12-05T18:30:00Z"))
        );
        assert!(
            parse_moment("5 Dec 18:30")
                .unwrap_err()
                .contains("YYYY-MM-DD HH:MM")
        );
    }

    #[test]
    fn several_drops_are_a_millisecond_apart() {
        let times = manual_drop_times(
            window(),
            at("2026-12-05T18:30:00Z"),
            3,
            at("2026-12-20T00:00:00Z"),
        )
        .unwrap();

        assert_eq!(
            times,
            [
                at("2026-12-05T18:30:00Z"),
                at("2026-12-05T18:30:00.001Z"),
                at("2026-12-05T18:30:00.002Z")
            ]
        );
    }

    #[test]
    fn a_drop_outside_the_counting_window_or_in_the_future_is_refused() {
        let now = at("2026-12-20T00:00:00Z");

        assert!(
            manual_drop_times(window(), at("2026-12-02T23:59:00Z"), 1, now)
                .unwrap_err()
                .contains("never score")
        );
        assert!(
            manual_drop_times(
                window(),
                at("2027-01-03T00:00:00Z"),
                2,
                at("2027-02-01T00:00:00Z")
            )
            .is_err()
        );
        assert!(
            manual_drop_times(window(), at("2026-12-21T00:00:00Z"), 1, now)
                .unwrap_err()
                .contains("future")
        );
        assert!(manual_drop_times(window(), at("2026-12-05T00:00:00Z"), 0, now).is_err());
        assert!(manual_drop_times(window(), at("2026-12-05T00:00:00Z"), 1001, now).is_err());
    }

    #[test]
    fn the_prompt_names_the_cells_or_warns_that_nothing_fits() {
        let when = at("2026-12-05T18:30:00Z");

        let fits = add_prompt("<@1>", "Ancient scale", 3, when, &["R1 C2".to_string()]);
        assert!(fits.starts_with("Add 3 × **Ancient scale** for <@1>"));
        assert!(fits.ends_with("It fits R1 C2."));

        let none = add_prompt("<@1>", "Ancient scale", 1, when, &[]);
        assert!(none.ends_with("so it will not score."));
    }

    #[test]
    fn the_added_message_counts_any_skipped_repeats() {
        assert_eq!(
            added_message("<@1>", "Glacor core", 2, 2),
            "Added 2 drops of **Glacor core** for <@1>."
        );
        assert!(
            added_message("<@1>", "Glacor core", 2, 1)
                .ends_with("1 drop at the same time was already recorded and was skipped.")
        );
    }

    #[test]
    fn a_menu_option_says_what_when_and_who_recorded_it() {
        let drop = StoredDrop {
            id: 7,
            item_name: "Glacor core".to_string(),
            occurred_at: at("2026-12-05T18:30:00Z"),
            added_by: None,
        };

        assert_eq!(
            drop_option(&drop),
            (
                "Glacor core · 05 Dec 2026 18:30 UTC".to_string(),
                "Found in the Adventurer's Log".to_string()
            )
        );
        let added = StoredDrop {
            added_by: Some(9),
            ..drop
        };
        assert_eq!(drop_option(&added).1, "Added by an admin");
    }
}
