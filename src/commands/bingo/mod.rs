pub(crate) mod create;
pub(crate) mod drops;
pub(crate) mod info;
pub(crate) mod leaderboard;
pub(crate) mod lifecycle;
pub(crate) mod list;
pub(crate) mod new_bingo;
pub(crate) mod summary;

use crate::commands::bingo::create::create;
use crate::commands::bingo::drops::drops;
use crate::commands::bingo::info::info;
use crate::commands::bingo::leaderboard::leaderboard;
use crate::commands::bingo::lifecycle::{archive, extend};
use crate::commands::bingo::list::list;
use crate::commands::help::group_help;
use crate::commands::relink::relink;
use crate::commands::remove::{remove, restore};
use crate::commands::ruleset::ruleset;
use crate::commands::signup::{join, link};
use crate::state::{Context, Error};

/// Manage bingos on this server.
#[poise::command(
    slash_command,
    guild_only,
    subcommands(
        "create",
        "list",
        "info",
        "extend",
        "archive",
        "join",
        "link",
        "remove",
        "restore",
        "relink",
        "leaderboard",
        "drops",
        "ruleset",
        "group_help"
    ),
    subcommand_required
)]
pub async fn bingo(_ctx: Context<'_>) -> Result<(), Error> {
    Ok(())
}
