pub mod access;
mod bingo;
mod board;
mod claim;
mod common;
mod confirm;
mod create_wizard;
mod donation;
mod drop_admin;
pub mod errors;
pub mod events;
mod help;
mod itemset;
mod itemset_build;
mod itemset_subset;
mod money;
mod pagination;
mod payment;
mod payout;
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

/// The category given to commands still in testing, so registration and `/help` can tell them
/// from released ones.
pub const TESTING: &str = "testing";

/// Commands every server gets, registered globally.
fn released() -> Vec<poise::Command<Data, Error>> {
    vec![
        ping::ping(),
        bingo::bingo(),
        board::board(),
        claim::drop_command(),
        help::help(),
        itemset::itemset(),
        payment::payment(),
        payout::payout(),
        team::team(),
        theme::theme(),
        tile::tile(),
    ]
}

/// Commands being tried out before release, registered only on the development server named by
/// `DEV_GUILD_ID`. Release one by moving it to [`released`].
///
/// New subcommands of a released group are tried out under a `/beta` group, kept in
/// `commands/beta.rs` while it has any, and released by moving them into their group's
/// `subcommands` list.
fn in_testing() -> Vec<poise::Command<Data, Error>> {
    vec![]
}

/// Every slash command the bot handles: the released ones, then those in testing, each marked
/// with the [`TESTING`] category.
pub fn all() -> Vec<poise::Command<Data, Error>> {
    let mut commands = released();
    commands.extend(in_testing().into_iter().map(|mut command| {
        command.category = Some(TESTING.into());
        command
    }));
    commands
}

/// Whether a command is still in testing.
pub fn is_testing(command: &poise::Command<Data, Error>) -> bool {
    command.category.as_deref() == Some(TESTING)
}

/// Registers the slash commands with Discord: released commands globally, on every server the
/// bot is in, and commands in testing on the development server only.
///
/// The development server's list is always replaced, even when nothing is in testing, so copies
/// left from registering everything there do not show twice beside the global ones. Without a
/// `dev_guild_id`, commands in testing are not registered anywhere.
///
/// # Errors
/// Returns the serenity error if Discord rejects a registration request.
pub async fn register(
    ctx: &serenity::Context,
    commands: &[poise::Command<Data, Error>],
    dev_guild_id: Option<serenity::GuildId>,
) -> Result<(), serenity::Error> {
    let slash = |testing: bool| -> Vec<_> {
        commands
            .iter()
            .filter(|command| is_testing(command) == testing)
            .filter_map(|command| command.create_as_slash_command())
            .collect()
    };
    let (released, testing) = (slash(false), slash(true));
    serenity::Command::set_global_commands(ctx, released).await?;
    match dev_guild_id {
        Some(guild_id) => {
            guild_id.set_commands(ctx, testing).await?;
        }
        None if !testing.is_empty() => {
            tracing::warn!(
                count = testing.len(),
                "commands in testing are not registered because DEV_GUILD_ID is not set"
            );
        }
        None => {}
    }
    Ok(())
}
