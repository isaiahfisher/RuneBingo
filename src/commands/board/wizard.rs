use std::time::Duration;

use poise::futures_util::StreamExt;
use poise::serenity_prelude as serenity;
use serenity::{
    ActionRowComponent, ComponentInteraction, ComponentInteractionCollector,
    ComponentInteractionDataKind, CreateActionRow, CreateAttachment, CreateButton, CreateEmbed,
    CreateInputText, CreateInteractionResponse, CreateModal, CreateSelectMenu,
    CreateSelectMenuKind, CreateSelectMenuOption, EditInteractionResponse, InputTextStyle,
    ModalInteraction, ModalInteractionCollector,
};

use crate::commands::board::editor::Editor;
use crate::commands::board::grid::render_grid;
use crate::commands::board::picker::{Menu, Picker};
use crate::commands::board::picture::{checked_board_picture, missing_warning};
use crate::commands::common::{Responder, close_message, plural};
use crate::commands::tile::input::parse_tile_form;
use crate::commands::tile::messages::cell_label;
use crate::db::catalog::{self, Catalog};
use crate::db::count_mode::CountMode;
use crate::db::tiles::{self, Target};
use crate::state::{Context, Error};

const SEARCH: &str = "board-search";
const FORM: &str = "board-form";
const MODE: &str = "board-mode";
const JUMP: &str = "board-jump";
const PREVIOUS: &str = "board-previous";
const SAVE: &str = "board-save";
const CLEAR: &str = "board-clear";
const DONE: &str = "board-done";

const SEARCH_FORM: &str = "board-search-form";
const AMOUNT_FORM: &str = "board-amount-form";
const JUMP_FORM: &str = "board-jump-form";

const IDLE_TIMEOUT: Duration = Duration::from_secs(900);

/// The most cells listed in the warning about pictures that could not be drawn.
const MAX_WARNING_LINES: usize = 5;

/// Something the admin did in the editor: pressed a control, or sent one of its forms.
enum Event {
    Press(Box<ComponentInteraction>),
    Form(Box<ModalInteraction>),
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

/// A picker menu as a Discord select menu.
fn select_row(menu: Menu) -> CreateActionRow {
    let options = menu
        .options
        .into_iter()
        .map(|option| {
            CreateSelectMenuOption::new(option.label, option.value)
                .description(option.description)
                .default_selection(option.selected)
        })
        .collect();
    CreateActionRow::SelectMenu(
        CreateSelectMenu::new(menu.custom_id, CreateSelectMenuKind::String { options })
            .placeholder(menu.placeholder)
            .min_values(1)
            .max_values(1),
    )
}

/// What the board picture above the editor shows: whether there is one, and the warning for
/// pictures it could not draw.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct Shown {
    picture: bool,
    warning: Option<String>,
}

/// A freshly drawn board picture, or `None` when drawing failed, and what it shows.
struct Drawn {
    file: Option<CreateAttachment>,
    shown: Shown,
}

/// Draws the stored board as `/board show` does, with a warning for missing art.
async fn draw_board(ctx: Context<'_>, editor: &Editor, catalog: &Catalog) -> Drawn {
    let (file, missing, cells) =
        checked_board_picture(ctx, &editor.bingo, &editor.tiles(), catalog).await;
    let warning = (!cells.is_empty()).then(|| missing_warning(&cells, &missing, MAX_WARNING_LINES));
    Drawn {
        shown: Shown {
            picture: file.is_some(),
            warning,
        },
        file,
    }
}

/// The embed and controls for the cell under the cursor.
///
/// With a board picture above it, the embed only describes the cell under the cursor; without one,
/// because drawing failed, it starts with the board as a text grid. Discord allows five rows of
/// controls: up to three picker menus, then the cell's settings, then moving and saving.
fn screen(editor: &Editor, picker: &Picker, shown: &Shown) -> (CreateEmbed, Vec<CreateActionRow>) {
    let (row, column) = editor.cursor_cell();
    let rows = editor.bingo.board_rows.max(0) as usize;
    let columns = editor.bingo.board_columns.max(0) as usize;
    let mut description = if shown.picture {
        String::new()
    } else {
        render_grid(rows, columns, &editor.preview_cells())
            .map(|grid| format!("{grid}\n"))
            .unwrap_or_default()
    };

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
    let wording: Vec<String> = [
        editor
            .pending
            .label
            .as_ref()
            .map(|label| format!("Labelled **{label}**")),
        editor
            .pending
            .detail
            .as_ref()
            .map(|detail| format!("Detail line **{detail}**")),
    ]
    .into_iter()
    .flatten()
    .collect();
    description.push_str(&wording.join("\n"));
    if let Some(empty) = picker.empty_message() {
        description.push_str(&format!("\n{empty}"));
    }
    if let Some(notice) = &editor.notice {
        description.push_str(&format!("\n⚠️ {notice}"));
    }
    if let Some(warning) = &shown.warning {
        description.push_str(&format!(
            "\n\nSome pictures could not be drawn and show a placeholder. Add them with `/tile art`:\n{warning}"
        ));
    }

    let embed = CreateEmbed::new()
        .title(format!("Board: {}", editor.bingo.name))
        .description(description)
        .footer(serenity::CreateEmbedFooter::new(format!(
            "{} of {} filled · pick where the drop is from, then the drop",
            editor.filled(),
            plural(editor.cells() as i64, "cell"),
        )));

    let mut components: Vec<CreateActionRow> = picker
        .menus(editor.pending.target.as_ref())
        .into_iter()
        .map(select_row)
        .collect();

    let mut settings = vec![
        CreateButton::new(SEARCH).label("Search"),
        CreateButton::new(FORM)
            .label("Amount, label and detail")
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

/// A one-line text input for a form, optionally filled in already.
fn text_input(label: &str, custom_id: &str, value: &str, required: bool) -> CreateActionRow {
    CreateActionRow::InputText(
        CreateInputText::new(InputTextStyle::Short, label, custom_id)
            .value(value)
            .required(required),
    )
}

/// The form a button opens, if it opens one.
fn form_for(custom_id: &str, editor: &Editor, picker: &Picker) -> Option<CreateModal> {
    let pending = &editor.pending;
    match custom_id {
        SEARCH => Some(
            CreateModal::new(SEARCH_FORM, "Search items and sets").components(vec![text_input(
                "Name contains (blank to stop searching)",
                "text",
                picker.search_text(),
                false,
            )]),
        ),
        FORM => Some(
            CreateModal::new(AMOUNT_FORM, "Amount, label and detail").components(vec![
                text_input(
                    "Drops needed",
                    "count",
                    &pending.required_count.to_string(),
                    true,
                ),
                text_input(
                    "Label (optional)",
                    "label",
                    pending.label.as_deref().unwrap_or(""),
                    false,
                ),
                text_input(
                    "Detail line under the name (optional)",
                    "detail",
                    pending.detail.as_deref().unwrap_or(""),
                    false,
                ),
            ]),
        ),
        JUMP => Some(
            CreateModal::new(JUMP_FORM, "Jump to a cell").components(vec![
                text_input("Row", "row", "", true),
                text_input("Column", "column", "", true),
            ]),
        ),
        _ => None,
    }
}

/// The text typed into each field of a sent form, in order.
fn form_values(form: &ModalInteraction) -> Vec<String> {
    form.data
        .components
        .iter()
        .flat_map(|row| &row.components)
        .filter_map(|component| match component {
            ActionRowComponent::InputText(input) => Some(input.value.clone().unwrap_or_default()),
            _ => None,
        })
        .collect()
}

/// Applies a sent form to the editor, leaving a notice when what was typed is not usable.
fn apply_form(form: &ModalInteraction, editor: &mut Editor, picker: &mut Picker) {
    let values = form_values(form);
    let value = |index: usize| values.get(index).map(String::as_str).unwrap_or("");
    match form.data.custom_id.as_str() {
        SEARCH_FORM => picker.search(value(0)),
        AMOUNT_FORM => match parse_tile_form(value(0), value(1), value(2)) {
            Ok(values) => editor.apply_form(values),
            Err(message) => editor.notice = Some(message),
        },
        JUMP_FORM => {
            let number = |index: usize| value(index).trim().parse::<i64>().ok();
            match (number(0), number(1)) {
                (Some(row), Some(column)) => {
                    if let Err(message) = editor.jump(row, column) {
                        editor.notice = Some(message);
                    }
                }
                _ => editor.notice = Some("Row and column must be whole numbers.".to_string()),
            }
        }
        _ => {}
    }
}

/// The edit that shows the current screen. `redrawn` is `None` when the board was not drawn again,
/// which leaves the picture as it is; a fresh drawing replaces it, and a failed one removes it.
fn screen_edit(
    editor: &Editor,
    picker: &Picker,
    shown: &Shown,
    redrawn: Option<Option<CreateAttachment>>,
) -> EditInteractionResponse {
    let (embed, components) = screen(editor, picker, shown);
    let edit = EditInteractionResponse::new()
        .embed(embed)
        .components(components);
    match redrawn {
        Some(Some(file)) => edit.new_attachment(file),
        Some(None) => edit.clear_attachments(),
        None => edit,
    }
}

/// Saves or clears the cell under the cursor and records what happened in the notice. Returns
/// whether the stored board changed.
///
/// # Errors
/// Returns an error if the database rejects the change.
async fn store(pool: &sqlx::PgPool, custom_id: &str, editor: &mut Editor) -> anyhow::Result<bool> {
    if custom_id == CLEAR {
        let (row, column) = editor.cursor_cell();
        tiles::clear(pool, editor.bingo.id, row, column).await?;
        editor.cleared();
        editor.notice = Some(format!("Cleared {}.", cell_label(row, column)));
        return Ok(true);
    }
    match editor.build() {
        Ok(new_tile) => {
            let placement = tiles::place(pool, &new_tile).await?;
            let cell = cell_label(placement.tile.row, placement.tile.column);
            editor.saved(placement.tile);
            editor.notice = Some(if editor.next() {
                format!("Saved {cell}.")
            } else {
                format!("Saved {cell}, the last cell. Press Done when you are finished.")
            });
            Ok(true)
        }
        Err(message) => {
            editor.notice = Some(message);
            Ok(false)
        }
    }
}

/// Runs the board editor until the admin presses Done or leaves it idle for fifteen minutes.
///
/// The editor works through the board one cell at a time. The admin picks the cell's drop with
/// the [`Picker`] menus or a typed search, sets the amount and label in a form, and saves.
/// Every save is written to the database at once and the cursor moves on, so nothing is lost if
/// the editor is closed or the bot restarts.
///
/// The board picture `/board show` draws sits above the editor. It is drawn when the editor
/// opens and again after each Save or Clear, the only presses that change the stored board;
/// moving and picking leave it as it is, and the cell under the cursor is described in the embed.
/// When drawing fails the embed shows the board as a text grid instead.
///
/// Every press and sent form is acknowledged first, then the message is edited, so drawing and
/// the database never put Discord's three-second limit at risk, and an edit that does not redraw
/// leaves the picture in place. Forms are opened without waiting for them: a sent form arrives as
/// its own event, and a dismissed one simply never does, so the editor keeps answering every other
/// control. The item catalog is loaded once, so menu presses are answered from memory.
///
/// # Errors
/// Returns an error if the database or Discord rejects a request.
pub async fn run(ctx: Context<'_>, mut editor: Editor) -> Result<(), Error> {
    ctx.defer_ephemeral().await?;
    let pool = &ctx.data().db;
    let catalog = catalog::load(pool).await?;
    let mut picker = Picker::new(catalog.clone());

    let drawn = draw_board(ctx, &editor, &catalog).await;
    let mut shown = drawn.shown;
    let (embed, components) = screen(&editor, &picker, &shown);
    let mut opening = poise::CreateReply::default()
        .embed(embed)
        .components(components)
        .ephemeral(true);
    if let Some(file) = drawn.file {
        opening = opening.attachment(file);
    }
    let reply = ctx.send(opening).await?;
    let message_id = reply.message().await?.id;
    let author = ctx.author().id;
    let mut presses = Box::pin(
        ComponentInteractionCollector::new(ctx)
            .message_id(message_id)
            .author_id(author)
            .stream(),
    );
    let mut forms = Box::pin(
        ModalInteractionCollector::new(ctx)
            .message_id(message_id)
            .author_id(author)
            .stream(),
    );
    let mut last = None;

    loop {
        let event = tokio::select! {
            press = presses.next() => press.map(|press| Event::Press(Box::new(press))),
            form = forms.next() => form.map(|form| Event::Form(Box::new(form))),
            () = tokio::time::sleep(IDLE_TIMEOUT) => None,
        };
        let Some(event) = event else {
            break;
        };
        editor.notice = None;

        let mut redrawn = None;
        let responder = match event {
            Event::Form(form) => {
                form.defer(ctx).await?;
                apply_form(&form, &mut editor, &mut picker);
                Responder::Modal(form)
            }
            Event::Press(press) => {
                let custom_id = press.data.custom_id.clone();
                if let Some(modal) = form_for(&custom_id, &editor, &picker) {
                    press
                        .create_response(ctx, CreateInteractionResponse::Modal(modal))
                        .await?;
                    last = Some(Responder::Component(press));
                    continue;
                }
                press.defer(ctx).await?;
                match custom_id.as_str() {
                    SAVE | CLEAR => {
                        if store(pool, &custom_id, &mut editor).await? {
                            let drawn = draw_board(ctx, &editor, &catalog).await;
                            shown = drawn.shown;
                            redrawn = Some(drawn.file);
                        }
                    }
                    DONE => {
                        let message = format!(
                            "**{}** has {} of {} on its board. See it with `/board show`, and carry on with `/board edit` or `/tile set`.",
                            editor.bingo.name,
                            editor.filled(),
                            plural(editor.cells() as i64, "cell"),
                        );
                        press
                            .edit_response(
                                ctx,
                                EditInteractionResponse::new()
                                    .embed(closing_screen("Board editor closed", &message))
                                    .components(Vec::new()),
                            )
                            .await?;
                        return Ok(());
                    }
                    MODE => editor.toggle_mode(),
                    PREVIOUS => {
                        editor.previous();
                    }
                    other => {
                        if let ComponentInteractionDataKind::StringSelect { values } =
                            &press.data.kind
                        {
                            let value = values.first().map(String::as_str).unwrap_or("");
                            if let Some(target) = picker.handle(other, value) {
                                editor.pick(target);
                            }
                        }
                    }
                }
                Responder::Component(press)
            }
        };
        responder
            .edit(ctx, screen_edit(&editor, &picker, &shown, redrawn))
            .await?;
        last = Some(responder);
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
    fn the_requirement_reads_for_each_kind_of_pick() {
        let mut editor = editor();
        assert_eq!(requirement_text(&editor), "No drop picked yet");

        editor.pick(Target::Item {
            id: 1,
            name: "Bandos hilt".to_string(),
        });
        editor.apply_form(crate::commands::tile::input::TileForm {
            required_count: 2,
            label: None,
            detail: None,
        });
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

    fn description(shown: &Shown) -> String {
        let picker = Picker::new(crate::db::catalog::Catalog::default());
        let (embed, _) = screen(&editor(), &picker, shown);
        serde_json::to_value(&embed).unwrap()["description"]
            .as_str()
            .unwrap()
            .to_string()
    }

    #[test]
    fn the_text_grid_is_shown_only_without_a_board_picture() {
        let without = description(&Shown::default());
        let with = description(&Shown {
            picture: true,
            warning: Some("⚠️ `R1 C1`: no wiki icon for `Mystery`".to_string()),
        });

        assert!(without.starts_with("```"), "{without}");
        assert!(with.starts_with("**R1 C1** · cell 1 of"), "{with}");
        assert!(!with.contains("```"));
        assert!(
            with.ends_with("Add them with `/tile art`:\n⚠️ `R1 C1`: no wiki icon for `Mystery`")
        );
    }

    #[test]
    fn only_the_search_amount_and_jump_buttons_open_forms() {
        let editor = editor();
        let picker = Picker::new(crate::db::catalog::Catalog::default());

        for id in [SEARCH, FORM, JUMP] {
            assert!(form_for(id, &editor, &picker).is_some(), "{id}");
        }
        for id in [MODE, PREVIOUS, SAVE, CLEAR, DONE, "board-browse"] {
            assert!(form_for(id, &editor, &picker).is_none(), "{id}");
        }
    }
}
