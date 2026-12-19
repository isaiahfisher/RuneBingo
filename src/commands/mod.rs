pub mod access;
mod bingo;
mod board;
mod claim;
mod common;
mod create_wizard;
mod donation;
pub mod errors;
pub mod events;
mod help;
mod itemset;
mod itemset_build;
mod itemset_subset;
mod money;
mod pagination;
mod payment;
mod ping;
mod relink;
mod remove;
mod ruleset;
mod signup;
mod team;
mod theme;
mod tile;

use poise::serenity_prelude as serenity;

use crate::state::{Data, Error};

/// Returns every slash command the bot exposes, for registration with poise.
pub fn all() -> Vec<poise::Command<Data, Error>> {
    vec![
        ping::ping(),
        bingo::bingo(),
        board::board(),
        claim::drop_command(),
        help::help(),
        itemset::itemset(),
        payment::payment(),
        team::team(),
        theme::theme(),
        tile::tile(),
    ]
}

/// Registers the slash commands with Discord.
///
/// With a `guild_id`, the commands are registered to that single guild (Discord server),
/// which takes effect immediately and suits development. Without one, they are registered
/// globally across every guild the bot is in, which Discord can take up to an hour to propagate.
///
/// # Errors
/// Returns the serenity error if Discord rejects the registration request.
pub async fn register(
    ctx: &serenity::Context,
    commands: &[poise::Command<Data, Error>],
    guild_id: Option<serenity::GuildId>,
) -> Result<(), serenity::Error> {
    match guild_id {
        Some(guild_id) => poise::builtins::register_in_guild(ctx, commands, guild_id).await,
        None => poise::builtins::register_globally(ctx, commands).await,
    }
}
