use poise::serenity_prelude as serenity;
use serenity::{Attachment, AutocompleteChoice, CreateAutocompleteResponse};

use crate::assets::{clean_name, name_from_file};
use crate::commands::board::picture::{theme_images, themed_board_picture};
use crate::commands::common::{
    author_id, autocomplete_bingo_name, find_bingo_or_reply, guild_id_of, plural, reply_private,
};
use crate::commands::help::group_help;
use crate::commands::tile::art::{autocomplete_image, store_upload};
use crate::db::assets;
use crate::db::catalog;
use crate::db::themes::{self, SERVER_THEMES, SaveOutcome, ThemeRow};
use crate::db::tiles;
use crate::render::theme::{
    BackgroundFit, FontChoice, LogoPosition, Preset, ThemeSettings, TileStyle, parse_settings,
    resolve, settings_json,
};
use crate::state::{Context, Error};

/// The largest theme file read, far more than any theme needs.
const MAX_THEME_FILE_BYTES: u32 = 64 * 1024;

/// The most theme names suggested at once, Discord's limit.
const SUGGESTION_LIMIT: i64 = 25;

/// Change how a bingo's board pictures look: pick a theme, try one, or make your server's own.
///
/// `list` and `preview` are open to everyone; the rest are for bingo admins, each carrying its own
/// check because the group also holds public commands.
#[poise::command(
    slash_command,
    guild_only,
    subcommands(
        "list",
        "use_theme",
        "preview",
        "save",
        "show",
        "delete",
        "upload",
        "group_help"
    ),
    subcommand_required
)]
pub async fn theme(_ctx: Context<'_>) -> Result<(), Error> {
    Ok(())
}

/// The quick options of `/theme save`, each replacing that part of the theme.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct QuickOptions {
    pub base: Option<Preset>,
    pub title_font: Option<FontChoice>,
    pub background: Option<String>,
    pub logo: Option<String>,
    pub logo_position: Option<LogoPosition>,
    pub footer: Option<String>,
    pub show_dates: Option<bool>,
    pub tile_style: Option<TileStyle>,
    pub background_fit: Option<BackgroundFit>,
}

/// Puts the quick options over theme settings. An empty `background`, `logo` or `footer`, or one
/// that is just `none`, removes that part.
pub fn apply_quick(mut settings: ThemeSettings, quick: QuickOptions) -> ThemeSettings {
    let clearable = |value: String| {
        let trimmed = value.trim();
        if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("none") {
            None
        } else {
            Some(trimmed.to_string())
        }
    };
    if quick.base.is_some() {
        settings.base = quick.base;
    }
    if quick.title_font.is_some() {
        settings.title_font = quick.title_font;
    }
    if let Some(background) = quick.background {
        settings.background_image = clearable(background);
    }
    if let Some(logo) = quick.logo {
        settings.logo = clearable(logo);
        if settings.logo.is_none() {
            settings.logo_position = None;
        }
    }
    if quick.logo_position.is_some() {
        settings.logo_position = quick.logo_position;
    }
    if let Some(footer) = quick.footer {
        settings.footer = clearable(footer);
    }
    if quick.show_dates.is_some() {
        settings.show_dates = quick.show_dates;
    }
    if quick.tile_style.is_some() {
        settings.tile_style = quick.tile_style;
    }
    if quick.background_fit.is_some() {
        settings.background_fit = quick.background_fit;
    }
    settings
}

/// Checks a name for a server theme: an image-style name that is not one of the bot's own.
///
/// # Errors
/// Returns a message for the admin when the name cannot be used.
pub fn check_theme_name(name: &str) -> Result<String, String> {
    let name = clean_name(name)?;
    if Preset::ALL
        .iter()
        .any(|preset| preset.name().eq_ignore_ascii_case(&name))
    {
        return Err(format!(
            "**{name}** is one of the bot's own themes. Pick another name, and start from it with `base`."
        ));
    }
    Ok(name)
}

/// One line describing a theme for `/theme list`.
fn theme_line(row: &ThemeRow) -> String {
    let base = parse_settings(&row.settings)
        .ok()
        .and_then(|settings| settings.base);
    match (row.is_global(), base) {
        (true, _) => format!("• **{}**", row.name),
        (false, Some(base)) if base.name() != row.name.to_lowercase() => {
            format!("• **{}** · based on {}", row.name, base.name())
        }
        (false, _) => format!("• **{}**", row.name),
    }
}

/// Suggests the themes this server can use whose names contain what has been typed.
async fn autocomplete_theme(ctx: Context<'_>, partial: &str) -> CreateAutocompleteResponse {
    suggest_themes(ctx, partial, false).await
}

/// Suggests this server's own themes whose names contain what has been typed.
async fn autocomplete_own_theme(ctx: Context<'_>, partial: &str) -> CreateAutocompleteResponse {
    suggest_themes(ctx, partial, true).await
}

async fn suggest_themes(
    ctx: Context<'_>,
    partial: &str,
    own_only: bool,
) -> CreateAutocompleteResponse {
    let found = async {
        let guild_id = guild_id_of(ctx)?;
        themes::search_names(
            &ctx.data().db,
            guild_id,
            partial,
            own_only,
            SUGGESTION_LIMIT,
        )
        .await
    }
    .await
    .unwrap_or_else(|error| {
        tracing::warn!(%error, "theme autocomplete failed");
        Vec::new()
    });
    CreateAutocompleteResponse::new().set_choices(
        found
            .into_iter()
            .map(|name| AutocompleteChoice::new(name.clone(), name))
            .collect(),
    )
}

/// Finds a theme this server can use, replying when there is none.
async fn find_theme_or_reply(ctx: Context<'_>, name: &str) -> Result<Option<ThemeRow>, Error> {
    let found = themes::find(&ctx.data().db, guild_id_of(ctx)?, name).await?;
    if found.is_none() {
        reply_private(
            ctx,
            format!(
                "There is no theme named **{}**. See them all with `/theme list`.",
                name.trim()
            ),
        )
        .await?;
    }
    Ok(found)
}

/// Reads theme JSON from an attached file, replying with the reason and returning `None` when it
/// cannot be read.
async fn read_file(ctx: Context<'_>, attachment: &Attachment) -> Result<Option<String>, Error> {
    if attachment.size > MAX_THEME_FILE_BYTES {
        reply_private(
            ctx,
            format!(
                "`{}` is too large for a theme file (at most {} KB).",
                attachment.filename,
                MAX_THEME_FILE_BYTES / 1024
            ),
        )
        .await?;
        return Ok(None);
    }
    let bytes = match attachment.download().await {
        Ok(bytes) => bytes,
        Err(error) => {
            tracing::warn!(%error, file = %attachment.filename, "failed to download a theme file");
            reply_private(
                ctx,
                "The file could not be downloaded from Discord. Try again.",
            )
            .await?;
            return Ok(None);
        }
    };
    match String::from_utf8(bytes) {
        Ok(text) => Ok(Some(text)),
        Err(_) => {
            reply_private(
                ctx,
                format!("`{}` is not a text file.", attachment.filename),
            )
            .await?;
            Ok(None)
        }
    }
}

/// Draws a bingo's board in a theme and sends it privately with `text`, or the text alone when
/// the picture cannot be drawn.
async fn send_preview(
    ctx: Context<'_>,
    bingo: &crate::db::bingos::Bingo,
    theme: crate::render::theme::Theme,
    text: String,
) -> Result<(), Error> {
    let pool = &ctx.data().db;
    let placed = tiles::all(pool, bingo.id).await?;
    let catalog = catalog::load(pool).await?;
    let picture = themed_board_picture(ctx, bingo, &placed, &catalog, theme).await;
    let mut reply = poise::CreateReply::default().content(text).ephemeral(true);
    match picture {
        Some(file) => reply = reply.attachment(file),
        None => {
            reply = reply.content(
                "The picture could not be drawn this time, so the theme could not be previewed.",
            )
        }
    }
    ctx.send(reply).await?;
    Ok(())
}

/// Lists the themes this server can use: the bot's own, then the server's.
///
/// With `bingo`, also says which theme that bingo uses. The reply is private.
#[poise::command(slash_command, guild_only)]
pub async fn list(
    ctx: Context<'_>,
    #[description = "Also show which theme this bingo uses"]
    #[autocomplete = "autocomplete_bingo_name"]
    bingo: Option<String>,
) -> Result<(), Error> {
    let pool = &ctx.data().db;
    let rows = themes::list(pool, guild_id_of(ctx)?).await?;
    let (global, own): (Vec<&ThemeRow>, Vec<&ThemeRow>) =
        rows.iter().partition(|row| row.is_global());
    let mut text = String::from("**The bot's themes**\n");
    for row in &global {
        text.push_str(&theme_line(row));
        text.push('\n');
    }
    text.push_str(&format!(
        "\n**This server's themes** ({} of {SERVER_THEMES})\n",
        own.len()
    ));
    if own.is_empty() {
        text.push_str("None yet. Make one with `/theme save`.\n");
    }
    for row in &own {
        text.push_str(&theme_line(row));
        text.push('\n');
    }
    if let Some(name) = bingo {
        let Some(bingo) = find_bingo_or_reply(ctx, &name).await? else {
            return Ok(());
        };
        let used = themes::for_bingo(pool, bingo.id).await?;
        text.push_str(&format!(
            "\n**{}** uses **{}**.",
            bingo.name,
            used.map_or("classic".to_string(), |row| row.name)
        ));
    }
    reply_private(ctx, text).await
}

/// Picks the theme a bingo's pictures use: `/board show`, `/board status` and previews.
///
/// The theme can be one of the bot's own, such as `parchment`, or one made on this server with
/// `/theme save`. The reply is private.
#[poise::command(
    slash_command,
    guild_only,
    rename = "use",
    check = "crate::commands::access::bingo_admin"
)]
pub async fn use_theme(
    ctx: Context<'_>,
    #[description = "The bingo"]
    #[autocomplete = "autocomplete_bingo_name"]
    bingo: String,
    #[description = "The theme"]
    #[autocomplete = "autocomplete_theme"]
    theme: String,
) -> Result<(), Error> {
    let Some(bingo) = find_bingo_or_reply(ctx, &bingo).await? else {
        return Ok(());
    };
    let Some(row) = find_theme_or_reply(ctx, &theme).await? else {
        return Ok(());
    };
    let theme_id =
        (!(row.is_global() && row.name.eq_ignore_ascii_case("classic"))).then_some(row.id);
    themes::set_for_bingo(&ctx.data().db, bingo.id, theme_id).await?;
    reply_private(
        ctx,
        format!(
            "**{}** now uses the **{}** theme. See it with `/board show`.",
            bingo.name, row.name
        ),
    )
    .await
}

/// Draws a bingo's board in a theme without changing the bingo, to try it first.
///
/// Without `theme`, draws the board in the theme the bingo uses now. The reply is private.
#[poise::command(slash_command, guild_only)]
pub async fn preview(
    ctx: Context<'_>,
    #[description = "The bingo"]
    #[autocomplete = "autocomplete_bingo_name"]
    bingo: String,
    #[description = "The theme to try (default: the bingo's own)"]
    #[autocomplete = "autocomplete_theme"]
    theme: Option<String>,
) -> Result<(), Error> {
    let Some(bingo) = find_bingo_or_reply(ctx, &bingo).await? else {
        return Ok(());
    };
    let row = match theme {
        Some(name) => match find_theme_or_reply(ctx, &name).await? {
            Some(row) => Some(row),
            None => return Ok(()),
        },
        None => themes::for_bingo(&ctx.data().db, bingo.id).await?,
    };
    let (name, settings) = match &row {
        Some(row) => (row.name.clone(), row.settings.clone()),
        None => ("classic".to_string(), "{}".to_string()),
    };
    let look = match parse_settings(&settings)
        .map_err(|error| vec![error])
        .and_then(|settings| resolve(&settings))
    {
        Ok(look) => look,
        Err(problems) => {
            return reply_private(
                ctx,
                format!(
                    "The **{name}** theme no longer reads:\n{}",
                    problems.join("\n")
                ),
            )
            .await;
        }
    };
    ctx.defer_ephemeral().await?;
    send_preview(
        ctx,
        &bingo,
        look,
        format!(
            "**{}** in the **{name}** theme. Use it with `/theme use`.",
            bingo.name
        ),
    )
    .await
}

/// Makes or changes one of this server's themes, from JSON, quick options, or both.
///
/// Changing a theme keeps what you leave out; give `json` or `json_file` to start over from that
/// JSON instead. Quick options go on top: `base` (a bot theme to start from), `title_font`,
/// `background` and `logo` (images uploaded with `/theme upload`), `logo_position`, `footer`,
/// `show_dates`, `tile_style` and `background_fit`. Type `none` to remove a background, logo or footer. Give `bingo`
/// to see the result on its board. See `/theme show` for the JSON fields. Each server can keep 25
/// themes. The reply is private.
#[poise::command(
    slash_command,
    guild_only,
    check = "crate::commands::access::bingo_admin"
)]
#[allow(clippy::too_many_arguments)]
pub async fn save(
    ctx: Context<'_>,
    #[description = "The theme's name"]
    #[autocomplete = "autocomplete_own_theme"]
    name: String,
    #[description = "The theme as JSON, replacing the theme's settings"] json: Option<String>,
    #[description = "The theme as a JSON file"] json_file: Option<Attachment>,
    #[description = "A bot theme to start from"] base: Option<Preset>,
    #[description = "The font of the title"] title_font: Option<FontChoice>,
    #[description = "An uploaded image covering the background, or none"]
    #[autocomplete = "autocomplete_image"]
    background: Option<String>,
    #[description = "An uploaded image to use as a logo, or none"]
    #[autocomplete = "autocomplete_image"]
    logo: Option<String>,
    #[description = "Where the logo sits"] logo_position: Option<LogoPosition>,
    #[description = "A line under the board, such as who hosts it, or none"] footer: Option<String>,
    #[description = "Show the bingo's dates under the title"] show_dates: Option<bool>,
    #[description = "Solid boxes, or outlines over the background (default with a background)"]
    tile_style: Option<TileStyle>,
    #[description = "Extend the picture to the background's shape (default), or crop the art"]
    background_fit: Option<BackgroundFit>,
    #[description = "A bingo to preview the theme on"]
    #[autocomplete = "autocomplete_bingo_name"]
    bingo: Option<String>,
) -> Result<(), Error> {
    let name = match check_theme_name(&name) {
        Ok(name) => name,
        Err(message) => return reply_private(ctx, message).await,
    };
    if json.is_some() && json_file.is_some() {
        return reply_private(ctx, "Give `json` or `json_file`, not both.").await;
    }
    let preview_bingo = match bingo {
        Some(bingo) => match find_bingo_or_reply(ctx, &bingo).await? {
            Some(bingo) => Some(bingo),
            None => return Ok(()),
        },
        None => None,
    };
    let guild_id = guild_id_of(ctx)?;
    let pool = &ctx.data().db;
    let given = match (&json, &json_file) {
        (Some(text), _) => Some(text.clone()),
        (None, Some(file)) => match read_file(ctx, file).await? {
            Some(text) => Some(text),
            None => return Ok(()),
        },
        (None, None) => None,
    };
    let start = match given {
        Some(text) => match parse_settings(&text) {
            Ok(settings) => settings,
            Err(message) => return reply_private(ctx, message).await,
        },
        None => match themes::find(pool, guild_id, &name).await? {
            Some(row) if !row.is_global() => parse_settings(&row.settings).unwrap_or_default(),
            _ => ThemeSettings::default(),
        },
    };
    let settings = apply_quick(
        start,
        QuickOptions {
            base,
            title_font,
            background,
            logo,
            logo_position,
            footer,
            show_dates,
            tile_style,
            background_fit,
        },
    );
    let look = match resolve(&settings) {
        Ok(look) => look,
        Err(problems) => {
            return reply_private(
                ctx,
                format!(
                    "The theme was not saved. Fix these first:\n{}",
                    problems
                        .iter()
                        .map(|problem| format!("• {problem}"))
                        .collect::<Vec<_>>()
                        .join("\n")
                ),
            )
            .await;
        }
    };
    let wanted = theme_images(&look);
    let found = assets::find_images(pool, guild_id, &wanted).await?;
    let absent: Vec<&String> = wanted
        .iter()
        .filter(|name| {
            !found
                .iter()
                .any(|asset| asset.name.eq_ignore_ascii_case(name))
        })
        .collect();

    let stored = settings_json(&settings, false);
    let outcome = themes::save(pool, guild_id, &name, &stored, author_id(ctx)?).await?;
    let mut text = match outcome {
        SaveOutcome::TooMany => {
            return reply_private(
                ctx,
                format!(
                    "This server already has {}. Delete one with `/theme delete` first.",
                    plural(SERVER_THEMES, "theme")
                ),
            )
            .await;
        }
        SaveOutcome::Created => format!("Made the theme **{name}**."),
        SaveOutcome::Replaced => format!(
            "Changed the theme **{name}**. Bingos using it show the change at their next picture."
        ),
    };
    for missing in absent {
        text.push_str(&format!(
            "\n⚠️ This server has no image named **{missing}** yet, so it is left out. Upload it with `/theme upload name:{missing}`."
        ));
    }
    text.push_str("\nUse it with `/theme use`.");
    match preview_bingo {
        Some(bingo) => {
            ctx.defer_ephemeral().await?;
            send_preview(ctx, &bingo, look, text).await
        }
        None => reply_private(ctx, text).await,
    }
}

/// Shows a theme's JSON, to copy and change, and lists every field a theme can set.
///
/// The reply is private.
#[poise::command(
    slash_command,
    guild_only,
    check = "crate::commands::access::bingo_admin"
)]
pub async fn show(
    ctx: Context<'_>,
    #[description = "The theme"]
    #[autocomplete = "autocomplete_theme"]
    theme: String,
) -> Result<(), Error> {
    let Some(row) = find_theme_or_reply(ctx, &theme).await? else {
        return Ok(());
    };
    let settings = parse_settings(&row.settings).unwrap_or_default();
    reply_private(
        ctx,
        format!(
            "**{}**\n```json\n{}\n```\n{}",
            row.name,
            settings_json(&settings, true),
            THEME_FIELDS
        ),
    )
    .await
}

/// Every field theme JSON can set, for `/theme show` and the help.
pub const THEME_FIELDS: &str = "**Fields** (all optional)\n\
    `base`: classic, parchment, panels or pirate · `title_font`: inter, anton, cinzel, pirata or playfair\n\
    `background_image`, `logo`: names of images uploaded with `/theme upload` · `logo_position`: top_left, top_right, top, bottom_left or bottom_right\n\
    `footer`: up to 120 characters · `show_dates`: true or false · `tile_style`: solid or outline (default outline with a background image) · `background_fit`: extend (default) or crop\n\
    `colors`: any of `background`, `title`, `subtitle`, `headers`, `cell`, `cell_border`, `empty_cell`, `cell_text`, `detail`, `badge`, `badge_text`, `done`, `done_border`, `progress`, `footer`, each like `#1E1F22` or `rgba(0, 0, 0, 0.6)`";

/// Deletes one of this server's themes. Bingos using it go back to the classic look.
///
/// The images it used stay uploaded. The reply is private.
#[poise::command(
    slash_command,
    guild_only,
    check = "crate::commands::access::bingo_admin"
)]
pub async fn delete(
    ctx: Context<'_>,
    #[description = "The theme to delete"]
    #[autocomplete = "autocomplete_own_theme"]
    theme: String,
) -> Result<(), Error> {
    match themes::delete(&ctx.data().db, guild_id_of(ctx)?, &theme).await? {
        Some(deleted) => {
            reply_private(
                ctx,
                format!(
                    "Deleted the theme **{deleted}**. Bingos that used it are back to the classic look."
                ),
            )
            .await
        }
        None => {
            reply_private(
                ctx,
                format!(
                    "This server has no theme of its own named **{}**. The bot's themes cannot be deleted.",
                    theme.trim()
                ),
            )
            .await
        }
    }
}

/// Uploads an image for themes to use as a background or logo.
///
/// The image joins this server's uploads (the same ones `/tile art` uses, listed by `/tile
/// images`): PNG, JPEG, WebP or GIF, up to 25 MB and 8000 pixels a side, shrunk to 4096. Uploading
/// under a name that is taken replaces that image everywhere it is used. The reply is private.
#[poise::command(
    slash_command,
    guild_only,
    check = "crate::commands::access::bingo_admin"
)]
pub async fn upload(
    ctx: Context<'_>,
    #[description = "The image (PNG, JPEG, WebP or GIF)"] file: Attachment,
    #[description = "A name for it (default its file name)"] name: Option<String>,
) -> Result<(), Error> {
    let chosen = name.unwrap_or_else(|| name_from_file(&file.filename));
    let image_name = match clean_name(&chosen) {
        Ok(image_name) => image_name,
        Err(message) => return reply_private(ctx, message).await,
    };
    ctx.defer_ephemeral().await?;
    if let Err(message) = store_upload(ctx, &file, &image_name).await? {
        return reply_private(ctx, message).await;
    }
    reply_private(
        ctx,
        format!(
            "Uploaded **{image_name}**. Use it with `/theme save name:<theme> background:{image_name}` or `logo:{image_name}`."
        ),
    )
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quick_options_go_over_the_settings_and_none_removes_a_part() {
        let start = ThemeSettings {
            base: Some(Preset::Pirate),
            logo: Some("Crest".to_string()),
            logo_position: Some(LogoPosition::TopRight),
            footer: Some("Old".to_string()),
            ..ThemeSettings::default()
        };

        let settings = apply_quick(
            start,
            QuickOptions {
                title_font: Some(FontChoice::Cinzel),
                background: Some(" Sea ".to_string()),
                logo: Some("none".to_string()),
                footer: Some(String::new()),
                ..QuickOptions::default()
            },
        );

        assert_eq!(settings.base, Some(Preset::Pirate));
        assert_eq!(settings.title_font, Some(FontChoice::Cinzel));
        assert_eq!(settings.background_image.as_deref(), Some("Sea"));
        assert_eq!(settings.logo, None);
        assert_eq!(settings.logo_position, None);
        assert_eq!(settings.footer, None);
    }

    #[test]
    fn a_server_theme_cannot_take_a_bot_themes_name() {
        assert!(check_theme_name("Parchment").is_err());
        assert!(check_theme_name("  ").is_err());
        assert_eq!(check_theme_name(" Black  Sails ").unwrap(), "Black Sails");
    }

    #[test]
    fn list_lines_name_the_base_of_a_server_theme() {
        let row = |guild_id: Option<i64>, name: &str, settings: &str| ThemeRow {
            id: 1,
            guild_id,
            name: name.to_string(),
            settings: settings.to_string(),
        };

        assert_eq!(
            theme_line(&row(None, "parchment", r#"{"base":"parchment"}"#)),
            "• **parchment**"
        );
        assert_eq!(
            theme_line(&row(Some(1), "Black Sails", r#"{"base":"pirate"}"#)),
            "• **Black Sails** · based on pirate"
        );
        assert_eq!(theme_line(&row(Some(1), "Plain", "{}")), "• **Plain**");
    }
}
