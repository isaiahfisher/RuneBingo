use crate::commands::bingo::lifecycle::{archive, extend};
use crate::commands::help::group_help;
use crate::state::{Context, Error};

/// Subcommands being tried out on the development server before they join their real groups.
///
/// Each one is written for the group it will be released in, such as `/bingo archive`, and moves
/// there by changing only where it is registered.
#[poise::command(
    slash_command,
    guild_only,
    subcommands("archive", "extend", "group_help"),
    subcommand_required
)]
pub async fn beta(_ctx: Context<'_>) -> Result<(), Error> {
    Ok(())
}
