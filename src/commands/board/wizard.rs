use std::time::Duration;

use anyhow::Result;
use poise::serenity_prelude as serenity;
use serenity::{
    ComponentInteractionCollector, ComponentInteractionDataKind, CreateActionRow, CreateButton,
    CreateEmbed, CreateInputText, CreateInteractionResponse, CreateInteractionResponseMessage,
    CreateSelectMenu, CreateSelectMenuKind, CreateSelectMenuOption, InputTextStyle,
};

use crate::commands::board::editor::{Editor, parse_value, target_value};
use crate::commands::board::grid::render_grid;
use crate::commands::common::{Responder, close_message, plural, truncate_label};
use crate::commands::pagination::{clamp_page, page_count};
use crate::commands::tile::input::parse_tile_form;
use crate::commands::tile::messages::cell_label;
use crate::db::count_mode::CountMode;
use crate::db::tiles::{self, Target};
use crate::state::{Context, Error};

const PICK: &str = "board-pick";
const PAGE_PREVIOUS: &str = "board-page-previous";
const PAGE_NEXT: &str = "board-page-next";
const SEARCH: &str = "board-search";
const FORM: &str = "board-form";
const MODE: &str = "board-mode";
const JUMP: &str = "board-jump";
const PREVIOUS: &str = "board-previous";
const SAVE: &str = "board-save";
const CLEAR: &str = "board-clear";
const DONE: &str = "board-done";

const PER_PAGE: i64 = 25;
const IDLE_TIMEOUT: Duration = Duration::from_secs(900);

/// The picker's one-line description of an option, shown under its name in the menu.
fn option_description(target: &Target) -> String {
    match target {
        Target::Item { .. } => "Single item".to_string(),
        Target::Set { size, .. } => format!("Item set · {}", plural(*size, "item")),
    }
}

/// How the cell's drop and amount read, for example "2× Bandos hilt" or "3 different from Hilts".
fn requirement_text(editor: &Editor) -> String {
    let pending = &editor.pending;
    match &pending.target {
        None => "No drop picked yet".to_string(),
        Some(Target::Item { name, .. }) => format!("{}× **{name}**", pending.required_count),
        Some(Target::Set { name, size, .. }) => match pending.mode {
            CountMode::Total => format!(
                "{} from **{name}** (a set of {size})",
                plural(i64::from(pending.required_count), "drop")
            ),
            CountMode::Distinct => format!(
                "{} different from **{name}** (a set of {size})",
                pending.required_count
            ),
        },
    }
}

/// Fetches the picker's targets for the editor's current search and page.
///
/// The page is pulled into range first, since a search can leave it past the end. Returns the
/// targets and the number of pages.
async fn load_page(pool: &sqlx::PgPool, editor: &mut Editor) -> Result<(Vec<Target>, i64)> {
    let total = tiles::count_targets(pool, &editor.search).await?;
    let total_pages = page_count(total, PER_PAGE);
    editor.page = clamp_page(editor.page, total_pages);
    let shown =
        tiles::search_targets(pool, &editor.search, PER_PAGE, editor.page * PER_PAGE).await?;
    Ok((shown, total_pages))
}

/// The embed and controls for the cell under the cursor.
fn screen(
    editor: &Editor,
    page_targets: &[Target],
    total_pages: i64,
) -> (CreateEmbed, Vec<CreateActionRow>) {
    let (row, column) = editor.cursor_cell();
    let rows = editor.bingo.board_rows.max(0) as usize;
    let columns = editor.bingo.board_columns.max(0) as usize;
    let mut description = render_grid(rows, columns, &editor.preview_cells())
        .map(|grid| format!("{grid}\n"))
        .unwrap_or_default();

    let state = match (editor.existing().is_some(), editor.is_dirty()) {
        (_, true) => "● unsaved changes",
        (true, false) => "saved",
        (false, false) => "empty",
    };
    description.push_str(&format!(
        "**{}** · cell {} of {} · {state}\n{}\n",
        cell_label(row, column),
        editor.position(),
        editor.cells(),
        requirement_text(editor),
    ));
    description.push_str(&format!(
        "Worth {}",
        plural(i64::from(editor.pending.points), "point")
    ));
    if let Some(label) = &editor.pending.label {
        description.push_str(&format!(" · labelled **{label}**"));
    }
    if let Some(notice) = &editor.notice {
        description.push_str(&format!("\n⚠️ {notice}"));
    }

    let showing = if editor.search.is_empty() {
        "All items and sets".to_string()
    } else {
        format!("Matching \"{}\"", editor.search)
    };
    let picker = if page_targets.is_empty() {
        format!("{showing} · nothing to show")
    } else {
        format!("{showing} · page {} of {total_pages}", editor.page + 1)
    };
    let embed = CreateEmbed::new()
        .title(format!("Board: {}", editor.bingo.name))
        .description(description)
        .footer(serenity::CreateEmbedFooter::new(format!(
            "{} of {} filled · {picker}",
            editor.filled(),
            plural(editor.cells() as i64, "cell"),
        )));

    let mut components = Vec::new();
    if !page_targets.is_empty() {
        let chosen = editor.pending.target.as_ref();
        let options = page_targets
            .iter()
            .map(|target| {
                CreateSelectMenuOption::new(truncate_label(target.name()), target_value(target))
                    .description(option_description(target))
                    .default_selection(chosen == Some(target))
            })
            .collect::<Vec<_>>();
        components.push(CreateActionRow::SelectMenu(
            CreateSelectMenu::new(PICK, CreateSelectMenuKind::String { options })
                .placeholder("Pick the drop for this cell")
                .min_values(1)
                .max_values(1),
        ));
    }
    components.push(CreateActionRow::Buttons(vec![
        CreateButton::new(PAGE_PREVIOUS)
            .label("Previous page")
            .disabled(editor.page <= 0),
        CreateButton::new(PAGE_NEXT)
            .label("Next page")
            .disabled(editor.page >= total_pages - 1),
        CreateButton::new(SEARCH).label("Search"),
    ]));

    let mut settings = vec![
        CreateButton::new(FORM)
            .label("Amount, points, label")
            .style(serenity::ButtonStyle::Primary),
    ];
    if editor.pending.target.as_ref().is_some_and(Target::is_set) {
        let mode = match editor.pending.mode {
            CountMode::Total => "Counting: total drops",
            CountMode::Distinct => "Counting: different items",
        };
        settings.push(CreateButton::new(MODE).label(mode));
    }
    settings.push(CreateButton::new(JUMP).label("Jump to cell"));
    components.push(CreateActionRow::Buttons(settings));

    let save_label = if editor.at_last_cell() {
        "Save"
    } else {
        "Save and next"
    };
    components.push(CreateActionRow::Buttons(vec![
        CreateButton::new(PREVIOUS)
            .label("Previous cell")
            .disabled(editor.at_first_cell()),
        CreateButton::new(SAVE)
            .label(save_label)
            .style(serenity::ButtonStyle::Success)
            .disabled(editor.pending.target.is_none()),
        CreateButton::new(CLEAR)
            .label("Clear cell")
            .style(serenity::ButtonStyle::Danger)
            .disabled(editor.existing().is_none()),
        CreateButton::new(DONE).label("Done"),
    ]));
    (embed, components)
}

/// An embed with a title and message and no controls, shown when the editor ends.
fn closing_screen(title: &str, message: &str) -> CreateEmbed {
    CreateEmbed::new().title(title).description(message)
}

/// Runs the board editor until the admin presses Done or it times out.
///
/// The editor works through the board one cell at a time. For the cell under the cursor, the admin
/// picks a drop from a searchable menu of stored items and item sets, sets the amount, points and
/// label in a form, and saves. Every save is written to the database at once and the cursor moves
/// on, so nothing is lost if the editor is closed or the bot restarts.
///
/// # Errors
/// Returns an error if the database or Discord rejects a request.
pub async fn run(ctx: Context<'_>, mut editor: Editor) -> Result<(), Error> {
    let pool = &ctx.data().db;

    let (mut page_targets, mut total_pages) = load_page(pool, &mut editor).await?;
    let (embed, components) = screen(&editor, &page_targets, total_pages);
    let reply = ctx
        .send(
            poise::CreateReply::default()
                .embed(embed)
                .components(components)
                .ephemeral(true),
        )
        .await?;
    let message_id = reply.message().await?.id;
    let mut last = None;

    while let Some(press) = ComponentInteractionCollector::new(ctx)
        .message_id(message_id)
        .author_id(ctx.author().id)
        .timeout(IDLE_TIMEOUT)
        .await
    {
        let mut modal_response = None;
        last = Some(Responder::Component(Box::new(press.clone())));
        editor.notice = None;

        match press.data.custom_id.as_str() {
            PICK => {
                if let ComponentInteractionDataKind::StringSelect { values } = &press.data.kind {
                    let chosen = values.first().and_then(|value| parse_value(value));
                    let found = page_targets
                        .iter()
                        .find(|target| Some((target.is_set(), target.id())) == chosen);
                    if let Some(target) = found {
                        editor.pick(target.clone());
                    }
                }
            }
            PAGE_PREVIOUS => editor.page -= 1,
            PAGE_NEXT => editor.page += 1,
            SEARCH => {
                let modal = serenity::CreateQuickModal::new("Search items and sets")
                    .timeout(IDLE_TIMEOUT)
                    .field(
                        CreateInputText::new(InputTextStyle::Short, "Name contains", "")
                            .required(false),
                    );
                match press.quick_modal(ctx.serenity_context(), modal).await? {
                    Some(response) => {
                        let typed = response.inputs.first().cloned().unwrap_or_default();
                        editor.search = typed.trim().to_string();
                        editor.page = 0;
                        modal_response = Some(response.interaction);
                    }
                    None => continue,
                }
            }
            FORM => {
                let modal = serenity::CreateQuickModal::new("Amount, points and label")
                    .timeout(IDLE_TIMEOUT)
                    .field(
                        CreateInputText::new(InputTextStyle::Short, "Drops needed", "")
                            .value(editor.pending.required_count.to_string()),
                    )
                    .field(
                        CreateInputText::new(InputTextStyle::Short, "Points", "")
                            .value(editor.pending.points.to_string()),
                    )
                    .field(
                        CreateInputText::new(InputTextStyle::Short, "Label (optional)", "")
                            .required(false)
                            .value(editor.pending.label.clone().unwrap_or_default()),
                    );
                match press.quick_modal(ctx.serenity_context(), modal).await? {
                    Some(response) => {
                        let input = |index: usize| {
                            response.inputs.get(index).map(String::as_str).unwrap_or("")
                        };
                        match parse_tile_form(input(0), input(1), input(2)) {
                            Ok((count, points, label)) => editor.apply_form(count, points, label),
                            Err(message) => editor.notice = Some(message),
                        }
                        modal_response = Some(response.interaction);
                    }
                    None => continue,
                }
            }
            MODE => editor.toggle_mode(),
            JUMP => {
                let modal = serenity::CreateQuickModal::new("Jump to a cell")
                    .timeout(IDLE_TIMEOUT)
                    .field(CreateInputText::new(InputTextStyle::Short, "Row", ""))
                    .field(CreateInputText::new(InputTextStyle::Short, "Column", ""));
                match press.quick_modal(ctx.serenity_context(), modal).await? {
                    Some(response) => {
                        let number = |index: usize| {
                            response
                                .inputs
                                .get(index)
                                .and_then(|text| text.trim().parse::<i64>().ok())
                        };
                        match (number(0), number(1)) {
                            (Some(row), Some(column)) => {
                                if let Err(message) = editor.jump(row, column) {
                                    editor.notice = Some(message);
                                }
                            }
                            _ => {
                                editor.notice =
                                    Some("Row and column must be whole numbers.".to_string());
                            }
                        }
                        modal_response = Some(response.interaction);
                    }
                    None => continue,
                }
            }
            PREVIOUS => {
                editor.previous();
            }
            SAVE => match editor.build() {
                Ok(new_tile) => {
                    let placement = tiles::place(pool, &new_tile).await?;
                    let cell = cell_label(placement.tile.row, placement.tile.column);
                    editor.saved(placement.tile);
                    editor.notice = Some(format!("Saved {cell}."));
                    if !editor.next() {
                        editor.notice = Some(format!(
                            "Saved {cell}, the last cell. Press Done when you are finished."
                        ));
                    }
                }
                Err(message) => editor.notice = Some(message),
            },
            CLEAR => {
                let (row, column) = editor.cursor_cell();
                tiles::clear(pool, editor.bingo.id, row, column).await?;
                editor.cleared();
                editor.notice = Some(format!("Cleared {}.", cell_label(row, column)));
            }
            DONE => {
                let message = format!(
                    "**{}** has {} of {} on its board. See it with `/board show`, and carry on with `/board edit`.",
                    editor.bingo.name,
                    editor.filled(),
                    plural(editor.cells() as i64, "cell"),
                );
                press
                    .create_response(
                        ctx,
                        CreateInteractionResponse::UpdateMessage(
                            CreateInteractionResponseMessage::new()
                                .embed(closing_screen("Board editor closed", &message))
                                .components(Vec::new()),
                        ),
                    )
                    .await?;
                return Ok(());
            }
            _ => {}
        }

        (page_targets, total_pages) = load_page(pool, &mut editor).await?;
        let (embed, components) = screen(&editor, &page_targets, total_pages);
        let response = CreateInteractionResponse::UpdateMessage(
            CreateInteractionResponseMessage::new()
                .embed(embed)
                .components(components),
        );
        match modal_response {
            Some(modal) => {
                last = Some(Responder::Modal(Box::new(modal.clone())));
                modal.create_response(ctx, response).await?
            }
            None => press.create_response(ctx, response).await?,
        }
    }

    close_message(
        ctx,
        &reply,
        last.as_ref(),
        closing_screen(
            "Board editor timed out",
            "The editor was idle for too long. Every tile you saved is kept, and unsaved changes to the current cell were dropped. Carry on with `/board edit`.",
        ),
    )
    .await;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::bingo;

    fn editor() -> Editor {
        Editor::new(bingo(), Vec::new(), false)
    }

    #[test]
    fn options_describe_items_and_sets() {
        let item = Target::Item {
            id: 1,
            name: "a".to_string(),
        };
        let set = Target::Set {
            id: 2,
            name: "b".to_string(),
            size: 4,
        };

        assert_eq!(option_description(&item), "Single item");
        assert_eq!(option_description(&set), "Item set · 4 items");
    }

    #[test]
    fn the_requirement_reads_for_each_kind_of_pick() {
        let mut editor = editor();
        assert_eq!(requirement_text(&editor), "No drop picked yet");

        editor.pick(Target::Item {
            id: 1,
            name: "Bandos hilt".to_string(),
        });
        editor.apply_form(2, 1, None);
        assert_eq!(requirement_text(&editor), "2× **Bandos hilt**");

        editor.pick(Target::Set {
            id: 2,
            name: "Hilts".to_string(),
            size: 4,
        });
        assert_eq!(
            requirement_text(&editor),
            "2 drops from **Hilts** (a set of 4)"
        );
        editor.toggle_mode();
        assert_eq!(
            requirement_text(&editor),
            "2 different from **Hilts** (a set of 4)"
        );
    }
}
