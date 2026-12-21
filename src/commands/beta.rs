use crate::commands::bingo::lifecycle::{archive, extend};
use crate::commands::board::lock::resize;
use crate::commands::drop_admin::{add, remove};
use crate::commands::help::group_help;
use crate::state::{Context, Error};

/// Subcommands being tried out on the development server before they join their real groups.
///
/// Each nested group is named after the group its commands will be released in, so
/// `/beta bingo archive` becomes `/bingo archive`, and moves there by changing only where it is
/// registered.
#[poise::command(
    slash_command,
    guild_only,
    subcommands("beta_bingo", "beta_drop", "beta_board", "group_help"),
    subcommand_required
)]
pub async fn beta(_ctx: Context<'_>) -> Result<(), Error> {
    Ok(())
}

/// Future `/bingo` subcommands.
#[poise::command(
    slash_command,
    guild_only,
    rename = "bingo",
    subcommands("archive", "extend"),
    subcommand_required
)]
pub async fn beta_bingo(_ctx: Context<'_>) -> Result<(), Error> {
    Ok(())
}

/// Future `/drop` subcommands.
#[poise::command(
    slash_command,
    guild_only,
    rename = "drop",
    subcommands("add", "remove"),
    subcommand_required
)]
pub async fn beta_drop(_ctx: Context<'_>) -> Result<(), Error> {
    Ok(())
}

/// Future `/board` subcommands.
#[poise::command(
    slash_command,
    guild_only,
    rename = "board",
    subcommands("resize"),
    subcommand_required
)]
pub async fn beta_board(_ctx: Context<'_>) -> Result<(), Error> {
    Ok(())
}
