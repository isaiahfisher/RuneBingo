use std::sync::Arc;

use poise::serenity_prelude::GuildId;
use sqlx::PgPool;

use crate::assets::store::AssetFiles;
use crate::render::service::BoardRenderer;
use crate::runescape::RunescapeClient;

/// Shared application state handed to every command through `ctx.data()`.
///
/// Every field is cheap to clone because it wraps an internal `Arc`, so commands can borrow
/// them freely without any extra locking. `dev_guild_id` is the development server, where
/// commands in testing are registered and listed by `/help`.
pub struct Data {
    pub db: PgPool,
    pub runescape: RunescapeClient,
    pub renderer: Arc<BoardRenderer>,
    pub assets: Arc<AssetFiles>,
    pub dev_guild_id: Option<GuildId>,
}

/// Error type returned by every command. `anyhow::Error` lets `?` convert almost any error.
pub type Error = anyhow::Error;

/// The poise command context, specialised to this bot's `Data` and `Error` types.
pub type Context<'a> = poise::Context<'a, Data, Error>;
