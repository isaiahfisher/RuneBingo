use std::collections::HashSet;

use crate::commands::common::{autocomplete_item_name, autocomplete_set_name, reply_private};
use crate::db::item_sets::{self, CreateOutcome};
use crate::db::items::{self, Item};
use crate::state::{Context, Error};

const MAX_NAME_CHARS: usize = 100;
const MAX_REPLY_CHARS: usize = 1900;

/// Trims a set name and checks it fits the database rules, with a message for the user if not.
pub(crate) fn clean_set_name(input: &str) -> Result<String, String> {
    let name = input.trim();
    if name.is_empty() || name.chars().count() > MAX_NAME_CHARS {
        return Err(format!(
            "The name must be between 1 and {MAX_NAME_CHARS} characters."
        ));
    }
    Ok(name.to_string())
}

/// Every drop name given to the command, in the order given, trimmed and with repeats dropped.
///
/// `slots` are the one-item options and `more` is the comma-separated list. Blank entries are
/// skipped, and a repeat is any name already seen, ignoring case.
fn drop_names(slots: &[Option<String>], more: Option<&str>) -> Vec<String> {
    let listed = more.into_iter().flat_map(|text| text.split(','));
    let mut seen = HashSet::new();
    slots
        .iter()
        .flatten()
        .map(String::as_str)
        .chain(listed)
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .filter(|name| seen.insert(name.to_lowercase()))
        .map(str::to_string)
        .collect()
}

/// Adds items to `chosen` unless an item with the same id is already there.
fn add_unique(chosen: &mut Vec<Item>, found: impl IntoIterator<Item = Item>) {
    for item in found {
        if !chosen.iter().any(|existing| existing.id == item.id) {
            chosen.push(item);
        }
    }
}

/// Joins lines into a list for a reply, cutting it short with a count of the rest so the message
/// stays under Discord's limit.
fn bounded_list(lines: &[String], budget: usize) -> String {
    let mut text = String::new();
    for (shown, line) in lines.iter().enumerate() {
        if text.chars().count() + line.chars().count() + 1 > budget {
            text.push_str(&format!("…and {} more", lines.len() - shown));
            return text;
        }
        text.push_str(line);
        text.push('\n');
    }
    text.trim_end().to_string()
}

/// The reply when some drop names match no stored item, so nothing was saved.
fn unknown_message(unknown: &[String]) -> String {
    let lines: Vec<String> = unknown.iter().map(|name| format!("• {name}")).collect();
    format!(
        "Nothing was saved. {} not stored items, so pick names from the suggestions:\n{}",
        if unknown.len() == 1 {
            "This name is"
        } else {
            "These names are"
        },
        bounded_list(&lines, MAX_REPLY_CHARS)
    )
}

/// The reply after the set was created, listing what it holds.
pub(crate) fn created_message(name: &str, chosen: &[Item]) -> String {
    let lines: Vec<String> = chosen
        .iter()
        .map(|item| format!("• {}", item.name))
        .collect();
    let noun = if chosen.len() == 1 { "item" } else { "items" };
    format!(
        "Created **{name}** with {} {noun}:\n{}",
        chosen.len(),
        bounded_list(&lines, MAX_REPLY_CHARS)
    )
}

/// Creates a new item set from drops named in the command.
///
/// Every `item` option suggests stored items as you type, and `more_items` takes any number of
/// further names separated by commas, so a set of any size fits in one command. `include_set`
/// starts from the items of an existing set, for example to combine two bosses. Names match an
/// item's name or its Adventurer's Log spelling, ignoring case, and repeats are stored once. If any
/// name is not a stored item, nothing is saved and the reply lists the names to fix. Item sets
/// cannot be changed after they are created, because tiles rely on their size.
#[poise::command(
    slash_command,
    guild_only,
    check = "crate::commands::access::bingo_admin"
)]
#[allow(clippy::too_many_arguments)]
pub async fn build(
    ctx: Context<'_>,
    #[description = "Name for the new set, unique across all sets"] name: String,
    #[description = "Start from every item of an existing set"]
    #[autocomplete = "autocomplete_set_name"]
    include_set: Option<String>,
    #[description = "A drop to include"]
    #[autocomplete = "autocomplete_item_name"]
    item_1: Option<String>,
    #[description = "A drop to include"]
    #[autocomplete = "autocomplete_item_name"]
    item_2: Option<String>,
    #[description = "A drop to include"]
    #[autocomplete = "autocomplete_item_name"]
    item_3: Option<String>,
    #[description = "A drop to include"]
    #[autocomplete = "autocomplete_item_name"]
    item_4: Option<String>,
    #[description = "A drop to include"]
    #[autocomplete = "autocomplete_item_name"]
    item_5: Option<String>,
    #[description = "A drop to include"]
    #[autocomplete = "autocomplete_item_name"]
    item_6: Option<String>,
    #[description = "A drop to include"]
    #[autocomplete = "autocomplete_item_name"]
    item_7: Option<String>,
    #[description = "A drop to include"]
    #[autocomplete = "autocomplete_item_name"]
    item_8: Option<String>,
    #[description = "A drop to include"]
    #[autocomplete = "autocomplete_item_name"]
    item_9: Option<String>,
    #[description = "A drop to include"]
    #[autocomplete = "autocomplete_item_name"]
    item_10: Option<String>,
    #[description = "A drop to include"]
    #[autocomplete = "autocomplete_item_name"]
    item_11: Option<String>,
    #[description = "A drop to include"]
    #[autocomplete = "autocomplete_item_name"]
    item_12: Option<String>,
    #[description = "A drop to include"]
    #[autocomplete = "autocomplete_item_name"]
    item_13: Option<String>,
    #[description = "A drop to include"]
    #[autocomplete = "autocomplete_item_name"]
    item_14: Option<String>,
    #[description = "A drop to include"]
    #[autocomplete = "autocomplete_item_name"]
    item_15: Option<String>,
    #[description = "A drop to include"]
    #[autocomplete = "autocomplete_item_name"]
    item_16: Option<String>,
    #[description = "A drop to include"]
    #[autocomplete = "autocomplete_item_name"]
    item_17: Option<String>,
    #[description = "A drop to include"]
    #[autocomplete = "autocomplete_item_name"]
    item_18: Option<String>,
    #[description = "A drop to include"]
    #[autocomplete = "autocomplete_item_name"]
    item_19: Option<String>,
    #[description = "A drop to include"]
    #[autocomplete = "autocomplete_item_name"]
    item_20: Option<String>,
    #[description = "A drop to include"]
    #[autocomplete = "autocomplete_item_name"]
    item_21: Option<String>,
    #[description = "A drop to include"]
    #[autocomplete = "autocomplete_item_name"]
    item_22: Option<String>,
    #[description = "Any number of further drops, separated by commas"] more_items: Option<String>,
) -> Result<(), Error> {
    let pool = &ctx.data().db;

    let name = match clean_set_name(&name) {
        Ok(name) => name,
        Err(message) => return reply_private(ctx, message).await,
    };
    if item_sets::find_by_name(pool, &name).await?.is_some() {
        return reply_private(ctx, format!("An item set named **{name}** already exists.")).await;
    }

    let mut chosen = Vec::new();
    if let Some(set_name) = include_set {
        let Some(set) = item_sets::find_by_name(pool, &set_name).await? else {
            return reply_private(
                ctx,
                format!(
                    "There is no item set named **{}** to include. Nothing was saved.",
                    set_name.trim()
                ),
            )
            .await;
        };
        add_unique(
            &mut chosen,
            item_sets::items_in(pool, set.id, set.item_count, 0).await?,
        );
    }

    let slots = [
        item_1, item_2, item_3, item_4, item_5, item_6, item_7, item_8, item_9, item_10, item_11,
        item_12, item_13, item_14, item_15, item_16, item_17, item_18, item_19, item_20, item_21,
        item_22,
    ];
    let mut unknown = Vec::new();
    for drop in drop_names(&slots, more_items.as_deref()) {
        match items::find_by_name(pool, &drop).await? {
            Some(item) => add_unique(&mut chosen, [item]),
            None => unknown.push(drop),
        }
    }
    if !unknown.is_empty() {
        return reply_private(ctx, unknown_message(&unknown)).await;
    }
    if chosen.is_empty() {
        return reply_private(
            ctx,
            "Give at least one drop in the `item` options, `more_items` or `include_set`.",
        )
        .await;
    }

    let ids: Vec<i64> = chosen.iter().map(|item| item.id).collect();
    match item_sets::create_with_items(pool, &name, &ids).await? {
        CreateOutcome::Created(_) => reply_private(ctx, created_message(&name, &chosen)).await,
        CreateOutcome::NameTaken => {
            reply_private(
                ctx,
                format!(
                    "A set named **{name}** was just created by someone else. Nothing was saved."
                ),
            )
            .await
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(id: i64, name: &str) -> Item {
        Item {
            id,
            name: name.to_string(),
        }
    }

    fn slot(name: &str) -> Option<String> {
        Some(name.to_string())
    }

    #[test]
    fn a_set_name_is_trimmed_and_bounded() {
        assert_eq!(clean_set_name("  GWD1 hilts ").unwrap(), "GWD1 hilts");
        assert!(clean_set_name("   ").is_err());
        assert!(clean_set_name(&"x".repeat(100)).is_ok());
        assert!(clean_set_name(&"x".repeat(101)).is_err());
    }

    #[test]
    fn drop_names_come_from_the_slots_then_the_list_without_blanks_or_repeats() {
        let slots = [
            slot(" Bandos hilt "),
            None,
            slot("Armadyl hilt"),
            slot("  "),
        ];

        let names = drop_names(&slots, Some("Zamorak hilt, bandos HILT,, Saradomin hilt ,"));

        assert_eq!(
            names,
            [
                "Bandos hilt",
                "Armadyl hilt",
                "Zamorak hilt",
                "Saradomin hilt"
            ]
        );
    }

    #[test]
    fn no_drops_gives_no_names() {
        assert!(drop_names(&[None, None], None).is_empty());
        assert!(drop_names(&[], Some(" , ,")).is_empty());
    }

    #[test]
    fn the_same_item_is_only_added_once() {
        let mut chosen = vec![item(1, "Bandos hilt")];

        add_unique(
            &mut chosen,
            [item(1, "Bandos hilt"), item(2, "Armadyl hilt")],
        );

        assert_eq!(chosen.len(), 2);
    }

    #[test]
    fn replies_list_the_names_and_stay_short() {
        let created = created_message("Hilts", &[item(1, "Bandos hilt"), item(2, "Armadyl hilt")]);
        assert_eq!(
            created,
            "Created **Hilts** with 2 items:\n• Bandos hilt\n• Armadyl hilt"
        );

        let one = unknown_message(&["Bandos hlt".to_string()]);
        assert!(one.contains("This name is not"));
        assert!(one.ends_with("• Bandos hlt"));

        let many: Vec<String> = (0..500).map(|index| format!("Item {index}")).collect();
        let long = unknown_message(&many);
        assert!(long.chars().count() < 2000);
        assert!(long.contains("more"));
    }
}
