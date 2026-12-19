use std::collections::HashSet;
use std::time::Duration;

use poise::futures_util::StreamExt;
use poise::serenity_prelude as serenity;
use serenity::{
    ComponentInteractionCollector, ComponentInteractionDataKind, CreateActionRow, CreateButton,
    CreateEmbed, CreateInteractionResponse, CreateInteractionResponseMessage, CreateSelectMenu,
    CreateSelectMenuKind, CreateSelectMenuOption,
};

use crate::commands::common::{Responder, capped_list, close_message, truncate_label};
use crate::commands::itemset_build::created_message;
use crate::db::item_sets::{self, CreateOutcome};
use crate::db::items::Item;
use crate::state::{Context, Error};

const MENU_PREFIX: &str = "subset-menu-";
const SAVE: &str = "subset-save";
const CANCEL: &str = "subset-cancel";

const MENU_SIZE: usize = 25;
pub const MAX_ITEMS: usize = MENU_SIZE * 4;
const MAX_LISTED: usize = 40;
const IDLE_TIMEOUT: Duration = Duration::from_secs(600);

/// Applies one menu's submission: the items it shows are picked if ticked and dropped if not.
///
/// Each menu shows its own slice of the source set, so a submission speaks only for that slice
/// and picks made in other menus are kept.
fn apply_menu(chosen: &mut HashSet<i64>, shown: &[Item], ticked: &[i64]) {
    for item in shown {
        if ticked.contains(&item.id) {
            chosen.insert(item.id);
        } else {
            chosen.remove(&item.id);
        }
    }
}

/// The picked items in the source set's order.
fn picked<'a>(items: &'a [Item], chosen: &HashSet<i64>) -> Vec<&'a Item> {
    items
        .iter()
        .filter(|item| chosen.contains(&item.id))
        .collect()
}

/// The description of the picker: how many are picked and which.
fn summary(source: &str, items: &[Item], chosen: &HashSet<i64>) -> String {
    let picked = picked(items, chosen);
    let mut text = format!(
        "From **{source}** · {} of {} picked",
        picked.len(),
        items.len()
    );
    let bullets: Vec<String> = picked
        .iter()
        .map(|item| format!("• {}", item.name))
        .collect();
    if !bullets.is_empty() {
        text.push('\n');
        text.push_str(&capped_list(&bullets, MAX_LISTED));
    }
    text
}

/// The embed and controls: one multi-select menu per 25 items of the source set, then Save and
/// Cancel.
fn screen(
    name: &str,
    source: &str,
    items: &[Item],
    chosen: &HashSet<i64>,
) -> (CreateEmbed, Vec<CreateActionRow>) {
    let embed = CreateEmbed::new()
        .title(format!("New set: {name}"))
        .description(summary(source, items, chosen))
        .footer(serenity::CreateEmbedFooter::new(
            "Tick the items to keep, then Save set",
        ));

    let menus = items.chunks(MENU_SIZE).count();
    let mut rows: Vec<CreateActionRow> = items
        .chunks(MENU_SIZE)
        .enumerate()
        .map(|(index, shown)| {
            let options = shown
                .iter()
                .map(|item| {
                    CreateSelectMenuOption::new(truncate_label(&item.name), item.id.to_string())
                        .default_selection(chosen.contains(&item.id))
                })
                .collect::<Vec<_>>();
            let placeholder = if menus == 1 {
                "Tick the items to include".to_string()
            } else {
                let first = index * MENU_SIZE + 1;
                format!("Items {first} to {}", first + shown.len() - 1)
            };
            CreateActionRow::SelectMenu(
                CreateSelectMenu::new(
                    format!("{MENU_PREFIX}{index}"),
                    CreateSelectMenuKind::String { options },
                )
                .placeholder(placeholder)
                .min_values(0)
                .max_values(shown.len() as u8),
            )
        })
        .collect();
    rows.push(CreateActionRow::Buttons(vec![
        CreateButton::new(SAVE)
            .label("Save set")
            .style(serenity::ButtonStyle::Success)
            .disabled(chosen.is_empty()),
        CreateButton::new(CANCEL)
            .label("Cancel")
            .style(serenity::ButtonStyle::Danger),
    ]));
    (embed, rows)
}

/// An embed with a title and message and no controls, shown when the picker ends.
fn closing_screen(title: &str, message: &str) -> CreateEmbed {
    CreateEmbed::new().title(title).description(message)
}

/// Lets an admin tick which items of an existing set go into a new set, then saves it.
///
/// `items` is the source set's items in order and must hold at most [`MAX_ITEMS`], because
/// Discord allows four menus of 25 above the buttons. Nothing is saved until Save, and the picker
/// closes after ten idle minutes.
///
/// # Errors
/// Returns an error if the database or Discord rejects a request.
pub async fn run(
    ctx: Context<'_>,
    name: String,
    source: String,
    items: Vec<Item>,
) -> Result<(), Error> {
    let mut chosen = HashSet::new();
    let (embed, rows) = screen(&name, &source, &items, &chosen);
    let reply = ctx
        .send(
            poise::CreateReply::default()
                .embed(embed)
                .components(rows)
                .ephemeral(true),
        )
        .await?;
    let message_id = reply.message().await?.id;
    let mut presses = Box::pin(
        ComponentInteractionCollector::new(ctx)
            .message_id(message_id)
            .author_id(ctx.author().id)
            .stream(),
    );
    let mut last = None;

    while let Ok(Some(press)) = tokio::time::timeout(IDLE_TIMEOUT, presses.next()).await {
        let custom_id = press.data.custom_id.as_str();
        let finished = match custom_id {
            SAVE => {
                let ids: Vec<i64> = picked(&items, &chosen).iter().map(|item| item.id).collect();
                let embed = match item_sets::create_with_items(&ctx.data().db, &name, &ids).await? {
                    CreateOutcome::Created(_) => {
                        let kept: Vec<Item> =
                            picked(&items, &chosen).into_iter().cloned().collect();
                        closing_screen("Item set created", &created_message(&name, &kept))
                    }
                    CreateOutcome::NameTaken => closing_screen(
                        "Not saved",
                        &format!(
                            "A set named **{name}** was created while you were picking. Nothing was saved."
                        ),
                    ),
                };
                Some(embed)
            }
            CANCEL => Some(closing_screen("Cancelled", "Nothing was saved.")),
            _ => {
                let menu = custom_id
                    .strip_prefix(MENU_PREFIX)
                    .and_then(|index| index.parse::<usize>().ok());
                if let (Some(menu), ComponentInteractionDataKind::StringSelect { values }) =
                    (menu, &press.data.kind)
                {
                    let ticked: Vec<i64> = values
                        .iter()
                        .filter_map(|value| value.parse().ok())
                        .collect();
                    if let Some(shown) = items.chunks(MENU_SIZE).nth(menu) {
                        apply_menu(&mut chosen, shown, &ticked);
                    }
                }
                None
            }
        };

        let response = match &finished {
            Some(embed) => CreateInteractionResponseMessage::new()
                .embed(embed.clone())
                .components(Vec::new()),
            None => {
                let (embed, rows) = screen(&name, &source, &items, &chosen);
                CreateInteractionResponseMessage::new()
                    .embed(embed)
                    .components(rows)
            }
        };
        press
            .create_response(ctx, CreateInteractionResponse::UpdateMessage(response))
            .await?;
        if finished.is_some() {
            return Ok(());
        }
        last = Some(Responder::Component(Box::new(press)));
    }

    close_message(
        ctx,
        &reply,
        last.as_ref(),
        closing_screen(
            "Timed out",
            "The picker was idle for too long. Nothing was saved.",
        ),
    )
    .await;
    Ok(())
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

    fn araxxi() -> Vec<Item> {
        vec![
            item(1, "Araxxi's eye"),
            item(2, "Araxxi's fang"),
            item(3, "Araxxi's web"),
            item(4, "Spider leg top"),
        ]
    }

    #[test]
    fn a_menu_submission_only_changes_the_items_it_shows() {
        let items = araxxi();
        let mut chosen = HashSet::from([4]);

        apply_menu(&mut chosen, &items[..3], &[1, 3]);

        assert_eq!(chosen, HashSet::from([1, 3, 4]));

        apply_menu(&mut chosen, &items[..3], &[]);

        assert_eq!(chosen, HashSet::from([4]));
    }

    #[test]
    fn picks_come_back_in_the_source_order() {
        let items = araxxi();
        let chosen = HashSet::from([3, 1]);

        let names: Vec<&str> = picked(&items, &chosen)
            .iter()
            .map(|item| item.name.as_str())
            .collect();

        assert_eq!(names, ["Araxxi's eye", "Araxxi's web"]);
    }

    #[test]
    fn the_summary_counts_and_lists_the_picks() {
        let items = araxxi();
        let chosen = HashSet::from([2]);

        assert_eq!(
            summary("Araxxi drops", &items, &chosen),
            "From **Araxxi drops** · 1 of 4 picked\n• Araxxi's fang"
        );
    }

    #[test]
    fn a_long_set_gets_one_menu_per_25_items_and_the_buttons() {
        let items: Vec<Item> = (1..=61).map(|id| item(id, &format!("Pet {id}"))).collect();

        let (_, rows) = screen("Pets", "Boss pets", &items, &HashSet::new());

        assert_eq!(rows.len(), 4);
    }
}
