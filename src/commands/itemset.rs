use poise::serenity_prelude as serenity;
use serenity::CreateEmbed;

use crate::commands::common::{autocomplete_set_name, reply_private};
use crate::commands::help::group_help;
use crate::commands::itemset_build::{build, clean_set_name};
use crate::commands::itemset_subset::{self, MAX_ITEMS};
use crate::commands::pagination::{PageView, page_count, paged_reply};
use crate::db::item_sets::{self, ItemSetSummary};
use crate::db::items::Item;
use crate::state::{Context, Error};

const SETS_PER_PAGE: i64 = 10;
const ITEMS_PER_PAGE: i64 = 15;

/// Browse and build the shared library of item sets.
#[poise::command(
    slash_command,
    guild_only,
    subcommands("list", "show", "build", "subset", "group_help"),
    subcommand_required
)]
pub async fn itemset(_ctx: Context<'_>) -> Result<(), Error> {
    Ok(())
}

/// One line per set: its name and how many items it holds.
fn set_lines(sets: &[ItemSetSummary]) -> String {
    sets.iter()
        .map(|set| {
            let noun = if set.item_count == 1 { "item" } else { "items" };
            format!("**{}** · {} {noun}", set.name, set.item_count)
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// One bullet per item.
fn item_lines(items: &[Item]) -> String {
    items
        .iter()
        .map(|item| format!("• {}", item.name))
        .collect::<Vec<_>>()
        .join("\n")
}

/// Lists the item sets, ten to a page.
#[poise::command(slash_command, guild_only)]
pub async fn list(
    ctx: Context<'_>,
    #[description = "Only show sets whose name contains this"] search: Option<String>,
) -> Result<(), Error> {
    let pool = &ctx.data().db;
    let search = search.unwrap_or_default();

    if item_sets::count(pool, &search).await? == 0 {
        reply_private(ctx, "No item sets found.").await?;
        return Ok(());
    }

    let search = &search;
    paged_reply(ctx, move |page| async move {
        let total = item_sets::count(pool, search).await?;
        let total_pages = page_count(total, SETS_PER_PAGE);
        let sets = item_sets::list(pool, search, SETS_PER_PAGE, page * SETS_PER_PAGE).await?;

        let embed = CreateEmbed::new()
            .title("Item sets")
            .description(set_lines(&sets))
            .footer(serenity::CreateEmbedFooter::new(format!(
                "Page {} of {total_pages} · {total} sets",
                page + 1
            )));
        Ok(PageView { embed, total_pages })
    })
    .await
}

/// Shows the items inside one set, fifteen to a page.
#[poise::command(slash_command, guild_only)]
pub async fn show(
    ctx: Context<'_>,
    #[description = "Name of the set"]
    #[autocomplete = "autocomplete_set_name"]
    name: String,
) -> Result<(), Error> {
    let pool = &ctx.data().db;

    let Some(set) = item_sets::find_by_name(pool, &name).await? else {
        reply_private(
            ctx,
            format!("There is no item set named **{}**.", name.trim()),
        )
        .await?;
        return Ok(());
    };

    let set = &set;
    paged_reply(ctx, move |page| async move {
        let total_pages = page_count(set.item_count, ITEMS_PER_PAGE);
        let items =
            item_sets::items_in(pool, set.id, ITEMS_PER_PAGE, page * ITEMS_PER_PAGE).await?;

        let embed = CreateEmbed::new()
            .title(&set.name)
            .description(item_lines(&items))
            .footer(serenity::CreateEmbedFooter::new(format!(
                "Page {} of {total_pages} · {} items",
                page + 1,
                set.item_count
            )));
        Ok(PageView { embed, total_pages })
    })
    .await
}

/// Creates a new set from some of the items of an existing set, such as the hilts of a boss.
///
/// Opens a private picker listing the source set's items as tick boxes. Tick the ones to keep and
/// press Save set. Nothing is saved until then.
#[poise::command(
    slash_command,
    guild_only,
    check = "crate::commands::access::bingo_admin"
)]
pub async fn subset(
    ctx: Context<'_>,
    #[description = "Name for the new set, unique across all sets"] name: String,
    #[description = "The existing set to pick items from"]
    #[autocomplete = "autocomplete_set_name"]
    from_set: String,
) -> Result<(), Error> {
    let pool = &ctx.data().db;
    let name = match clean_set_name(&name) {
        Ok(name) => name,
        Err(message) => return reply_private(ctx, message).await,
    };
    if item_sets::find_by_name(pool, &name).await?.is_some() {
        return reply_private(ctx, format!("An item set named **{name}** already exists.")).await;
    }
    let Some(source) = item_sets::find_by_name(pool, &from_set).await? else {
        return reply_private(
            ctx,
            format!("There is no item set named **{}**.", from_set.trim()),
        )
        .await;
    };
    if source.item_count as usize > MAX_ITEMS {
        return reply_private(
            ctx,
            format!(
                "**{}** has {} items, more than the {MAX_ITEMS} the picker can show. Use `/itemset build` instead.",
                source.name, source.item_count
            ),
        )
        .await;
    }
    let items = item_sets::items_in(pool, source.id, source.item_count, 0).await?;
    itemset_subset::run(ctx, name, source.name, items).await
}

#[cfg(test)]
mod tests {
    use super::*;

    fn set(name: &str, item_count: i64) -> ItemSetSummary {
        ItemSetSummary {
            id: 1,
            name: name.to_string(),
            item_count,
        }
    }

    #[test]
    fn set_lines_show_the_name_and_a_correctly_pluralised_count() {
        let lines = set_lines(&[set("GWD1 hilts", 4), set("Single", 1)]);

        assert_eq!(lines, "**GWD1 hilts** · 4 items\n**Single** · 1 item");
    }

    #[test]
    fn item_lines_bullet_each_item() {
        let items = vec![
            Item {
                id: 1,
                name: "Bandos hilt".to_string(),
            },
            Item {
                id: 2,
                name: "Armadyl hilt".to_string(),
            },
        ];

        assert_eq!(item_lines(&items), "• Bandos hilt\n• Armadyl hilt");
    }
}
