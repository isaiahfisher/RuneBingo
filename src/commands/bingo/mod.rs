pub(crate) mod create;
pub(crate) mod info;
pub(crate) mod list;
pub(crate) mod new_bingo;
pub(crate) mod summary;

use crate::commands::bingo::create::create;
use crate::commands::bingo::info::info;
use crate::commands::bingo::list::list;
use crate::commands::relink::relink;
use crate::commands::remove::{remove, restore};
use crate::commands::signup::{join, link};
use crate::state::{Context, Error};

/// Manage bingos on this server.
#[poise::command(
    slash_command,
    guild_only,
    subcommands(
        "create", "list", "info", "join", "link", "remove", "restore", "relink"
    ),
    subcommand_required
)]
pub async fn bingo(_ctx: Context<'_>) -> Result<(), Error> {
    Ok(())
}
