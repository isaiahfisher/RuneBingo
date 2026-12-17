use std::time::Duration;

use anyhow::Result;
use poise::serenity_prelude as serenity;
use serenity::{
    ComponentInteractionCollector, ComponentInteractionDataKind, CreateActionRow, CreateButton,
    CreateEmbed, CreateInputText, CreateInteractionResponse, CreateInteractionResponseMessage,
    CreateSelectMenu, CreateSelectMenuKind, CreateSelectMenuOption, InputTextStyle,
};

use crate::commands::pagination::{clamp_page, page_count};
use crate::db::item_sets::{self, CreateOutcome};
use crate::db::items::{self, Item};
use crate::state::{Context, Error};

const PICK: &str = "build-pick";
const PREVIOUS: &str = "build-previous";
const NEXT: &str = "build-next";
const SEARCH: &str = "build-search";
const TOGGLE: &str = "build-toggle";
const SAVE: &str = "build-save";
const CANCEL: &str = "build-cancel";

const PER_PAGE: i64 = 25;
const MAX_NAME_CHARS: usize = 100;
const MAX_LISTED_IN_EMBED: usize = 30;
const IDLE_TIMEOUT: Duration = Duration::from_secs(600);

/// Which items the picker shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Source {
    AllItems,
    Selection,
}

/// Everything the builder remembers between button presses.
///
/// The draft lives only in the running bot: nothing is written to the database until Save.
struct Draft {
    name: String,
    selected: Vec<Item>,
    search: String,
    source: Source,
    page: i64,
}

impl Draft {
    fn new(name: String) -> Self {
        Self {
            name,
            selected: Vec::new(),
            search: String::new(),
            source: Source::AllItems,
            page: 0,
        }
    }
}

/// Trims a set name and checks it fits the database rules, with a message for the user if not.
fn clean_set_name(input: &str) -> Result<String, String> {
    let name = input.trim();
    if name.is_empty() || name.chars().count() > MAX_NAME_CHARS {
        return Err(format!(
            "The name must be between 1 and {MAX_NAME_CHARS} characters."
        ));
    }
    Ok(name.to_string())
}

/// Applies a select-menu submission to the selection.
///
/// The menu only shows one page, so a submission speaks only for the items on that page: items
/// from `page_items` that were chosen are added, and ones that were left unticked are removed.
/// Items from other pages are never touched. The result stays sorted by name.
fn apply_selection(selected: &mut Vec<Item>, page_items: &[Item], chosen_ids: &[i64]) {
    selected.retain(|item| !page_items.iter().any(|shown| shown.id == item.id));
    selected.extend(
        page_items
            .iter()
            .filter(|shown| chosen_ids.contains(&shown.id))
            .cloned(),
    );
    selected.sort_by(|a, b| {
        a.name
            .to_lowercase()
            .cmp(&b.name.to_lowercase())
            .then(a.id.cmp(&b.id))
    });
}

/// Shortens a name to fit Discord's 100 character limit for menu labels.
fn truncate_label(name: &str) -> String {
    name.chars().take(100).collect()
}

/// Fetches the items to show for the draft's current source and page.
///
/// The draft's page is pulled into range first, since a search or a removal can leave it past
/// the end. Returns the items and the number of pages.
async fn load_page(pool: &sqlx::PgPool, draft: &mut Draft) -> Result<(Vec<Item>, i64)> {
    match draft.source {
        Source::AllItems => {
            let total = items::count_matching(pool, &draft.search).await?;
            let total_pages = page_count(total, PER_PAGE);
            draft.page = clamp_page(draft.page, total_pages);
            let shown = items::search(pool, &draft.search, PER_PAGE, draft.page * PER_PAGE).await?;
            Ok((shown, total_pages))
        }
        Source::Selection => {
            let total_pages = page_count(draft.selected.len() as i64, PER_PAGE);
            draft.page = clamp_page(draft.page, total_pages);
            let start = (draft.page * PER_PAGE) as usize;
            let shown = draft
                .selected
                .iter()
                .skip(start)
                .take(PER_PAGE as usize)
                .cloned()
                .collect();
            Ok((shown, total_pages))
        }
    }
}

/// Builds the embed and controls for the current state of the draft.
fn screen(
    draft: &Draft,
    page_items: &[Item],
    total_pages: i64,
) -> (CreateEmbed, Vec<CreateActionRow>) {
    let mut description = format!("**{} selected**", draft.selected.len());
    for item in draft.selected.iter().take(MAX_LISTED_IN_EMBED) {
        description.push_str(&format!("\n• {}", item.name));
    }
    if draft.selected.len() > MAX_LISTED_IN_EMBED {
        description.push_str(&format!(
            "\n…and {} more",
            draft.selected.len() - MAX_LISTED_IN_EMBED
        ));
    }

    let showing = match draft.source {
        Source::AllItems if draft.search.is_empty() => "All items".to_string(),
        Source::AllItems => format!("Items matching \"{}\"", draft.search),
        Source::Selection => "Your selection".to_string(),
    };
    let footer = if page_items.is_empty() {
        format!("{showing} · nothing to show")
    } else {
        format!("{showing} · page {} of {total_pages}", draft.page + 1)
    };

    let embed = CreateEmbed::new()
        .title(format!("Building: {}", draft.name))
        .description(description)
        .footer(serenity::CreateEmbedFooter::new(footer));

    let mut rows = Vec::new();
    if !page_items.is_empty() {
        let options = page_items
            .iter()
            .map(|item| {
                CreateSelectMenuOption::new(truncate_label(&item.name), item.id.to_string())
                    .default_selection(draft.selected.iter().any(|chosen| chosen.id == item.id))
            })
            .collect::<Vec<_>>();
        let max = options.len() as u8;
        rows.push(CreateActionRow::SelectMenu(
            CreateSelectMenu::new(PICK, CreateSelectMenuKind::String { options })
                .placeholder("Tick the items to include")
                .min_values(0)
                .max_values(max),
        ));
    }

    let toggle_label = match draft.source {
        Source::AllItems => format!("Review selection ({})", draft.selected.len()),
        Source::Selection => "Back to all items".to_string(),
    };
    rows.push(CreateActionRow::Buttons(vec![
        CreateButton::new(PREVIOUS)
            .label("Previous")
            .disabled(draft.page <= 0),
        CreateButton::new(NEXT)
            .label("Next")
            .disabled(draft.page >= total_pages - 1),
        CreateButton::new(SEARCH)
            .label("Search")
            .disabled(draft.source == Source::Selection),
        CreateButton::new(TOGGLE).label(toggle_label),
    ]));
    rows.push(CreateActionRow::Buttons(vec![
        CreateButton::new(SAVE)
            .label("Save set")
            .style(serenity::ButtonStyle::Success)
            .disabled(draft.selected.is_empty()),
        CreateButton::new(CANCEL)
            .label("Cancel")
            .style(serenity::ButtonStyle::Danger),
    ]));

    (embed, rows)
}

/// An embed with a title and message and no controls, shown when the builder ends.
fn closing_screen(title: &str, message: &str) -> CreateEmbed {
    CreateEmbed::new().title(title).description(message)
}

/// Builds a new item set by picking items from the ones the bot already knows.
///
/// A private message shows the items chosen so far and a menu of 25 items per page, searchable
/// by name. Ticking items on a page adds them and unticking removes them, and picks carry across
/// pages and searches. Nothing is saved until Save, and the draft is lost if the bot restarts or
/// ten idle minutes pass. Items are never typed in: they must already exist.
#[poise::command(
    slash_command,
    guild_only,
    check = "crate::commands::access::bingo_admin"
)]
pub async fn build(
    ctx: Context<'_>,
    #[description = "Name for the new set, unique across all sets"] name: String,
) -> Result<(), Error> {
    let pool = &ctx.data().db;

    let name = match clean_set_name(&name) {
        Ok(name) => name,
        Err(message) => {
            ctx.send(
                poise::CreateReply::default()
                    .content(message)
                    .ephemeral(true),
            )
            .await?;
            return Ok(());
        }
    };
    if item_sets::find_by_name(pool, &name).await?.is_some() {
        ctx.send(
            poise::CreateReply::default()
                .content(format!("An item set named **{name}** already exists."))
                .ephemeral(true),
        )
        .await?;
        return Ok(());
    }

    let mut draft = Draft::new(name);
    let (mut page_items, mut total_pages) = load_page(pool, &mut draft).await?;
    let (embed, rows) = screen(&draft, &page_items, total_pages);
    let reply = ctx
        .send(
            poise::CreateReply::default()
                .embed(embed)
                .components(rows)
                .ephemeral(true),
        )
        .await?;
    let message_id = reply.message().await?.id;

    while let Some(press) = ComponentInteractionCollector::new(ctx)
        .message_id(message_id)
        .author_id(ctx.author().id)
        .timeout(IDLE_TIMEOUT)
        .await
    {
        let mut modal_response = None;

        match press.data.custom_id.as_str() {
            PICK => {
                if let ComponentInteractionDataKind::StringSelect { values } = &press.data.kind {
                    let chosen: Vec<i64> = values
                        .iter()
                        .filter_map(|value| value.parse().ok())
                        .collect();
                    apply_selection(&mut draft.selected, &page_items, &chosen);
                }
            }
            PREVIOUS => draft.page -= 1,
            NEXT => draft.page += 1,
            TOGGLE => {
                draft.source = match draft.source {
                    Source::AllItems => Source::Selection,
                    Source::Selection => Source::AllItems,
                };
                draft.page = 0;
            }
            SEARCH => {
                let modal = serenity::CreateQuickModal::new("Search items")
                    .timeout(IDLE_TIMEOUT)
                    .field(
                        CreateInputText::new(InputTextStyle::Short, "Name contains", "")
                            .required(false),
                    );
                match press.quick_modal(ctx.serenity_context(), modal).await? {
                    Some(response) => {
                        draft.search = response.inputs.first().cloned().unwrap_or_default();
                        draft.search = draft.search.trim().to_string();
                        draft.page = 0;
                        modal_response = Some(response.interaction);
                    }
                    None => continue,
                }
            }
            SAVE => {
                let ids: Vec<i64> = draft.selected.iter().map(|item| item.id).collect();
                let embed = match item_sets::create_with_items(pool, &draft.name, &ids).await? {
                    CreateOutcome::Created(_) => closing_screen(
                        "Item set created",
                        &format!("**{}** now holds {} items.", draft.name, ids.len()),
                    ),
                    CreateOutcome::NameTaken => closing_screen(
                        "Not saved",
                        &format!(
                            "A set named **{}** was created while you were building. Nothing was saved.",
                            draft.name
                        ),
                    ),
                };
                press
                    .create_response(
                        ctx,
                        CreateInteractionResponse::UpdateMessage(
                            CreateInteractionResponseMessage::new()
                                .embed(embed)
                                .components(Vec::new()),
                        ),
                    )
                    .await?;
                return Ok(());
            }
            CANCEL => {
                press
                    .create_response(
                        ctx,
                        CreateInteractionResponse::UpdateMessage(
                            CreateInteractionResponseMessage::new()
                                .embed(closing_screen("Cancelled", "Nothing was saved."))
                                .components(Vec::new()),
                        ),
                    )
                    .await?;
                return Ok(());
            }
            _ => {}
        }

        (page_items, total_pages) = load_page(pool, &mut draft).await?;
        let (embed, rows) = screen(&draft, &page_items, total_pages);
        let response = CreateInteractionResponse::UpdateMessage(
            CreateInteractionResponseMessage::new()
                .embed(embed)
                .components(rows),
        );
        match modal_response {
            Some(modal) => modal.create_response(ctx, response).await?,
            None => press.create_response(ctx, response).await?,
        }
    }

    reply
        .edit(
            ctx,
            poise::CreateReply::default()
                .embed(closing_screen(
                    "Timed out",
                    "The builder was idle for too long. Nothing was saved.",
                ))
                .components(Vec::new()),
        )
        .await?;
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

    fn ids(items: &[Item]) -> Vec<i64> {
        items.iter().map(|item| item.id).collect()
    }

    #[test]
    fn a_set_name_is_trimmed_and_bounded() {
        assert_eq!(clean_set_name("  GWD1 hilts ").unwrap(), "GWD1 hilts");
        assert!(clean_set_name("   ").is_err());
        assert!(clean_set_name(&"x".repeat(100)).is_ok());
        assert!(clean_set_name(&"x".repeat(101)).is_err());
    }

    #[test]
    fn ticking_items_adds_them_in_name_order() {
        let page = vec![
            item(1, "Armadyl hilt"),
            item(2, "Bandos hilt"),
            item(3, "Core"),
        ];
        let mut selected = Vec::new();

        apply_selection(&mut selected, &page, &[3, 1]);

        assert_eq!(ids(&selected), [1, 3]);
    }

    #[test]
    fn unticking_an_item_on_the_page_removes_it() {
        let page = vec![item(1, "Armadyl hilt"), item(2, "Bandos hilt")];
        let mut selected = page.clone();

        apply_selection(&mut selected, &page, &[2]);

        assert_eq!(ids(&selected), [2]);
    }

    #[test]
    fn picks_from_other_pages_are_left_alone() {
        let page = vec![item(2, "Bandos hilt")];
        let mut selected = vec![item(1, "Armadyl hilt"), item(9, "Zamorak hilt")];

        apply_selection(&mut selected, &page, &[2]);

        assert_eq!(ids(&selected), [1, 2, 9]);
    }

    #[test]
    fn submitting_nothing_clears_only_the_visible_page() {
        let page = vec![item(2, "Bandos hilt")];
        let mut selected = vec![item(1, "Armadyl hilt"), item(2, "Bandos hilt")];

        apply_selection(&mut selected, &page, &[]);

        assert_eq!(ids(&selected), [1]);
    }

    #[test]
    fn ids_that_are_not_on_the_page_are_ignored() {
        let page = vec![item(1, "Armadyl hilt")];
        let mut selected = Vec::new();

        apply_selection(&mut selected, &page, &[1, 42]);

        assert_eq!(ids(&selected), [1]);
    }

    #[test]
    fn long_labels_are_cut_to_discords_limit() {
        assert_eq!(truncate_label(&"x".repeat(150)).chars().count(), 100);
        assert_eq!(truncate_label("Short"), "Short");
    }
}
