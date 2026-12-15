use anyhow::{Context, Result};
use poise::serenity_prelude::GuildId;

/// Runtime configuration, read once at startup from environment variables.
///
/// `dev_guild_id` is optional: when set, slash commands are registered only to
/// that guild (Discord server), which makes them appear instantly while developing.
/// When absent, commands are registered globally.
pub struct Config {
    pub discord_token: String,
    pub database_url: String,
    pub dev_guild_id: Option<GuildId>,
}

impl Config {
    /// Builds a `Config` from `DISCORD_TOKEN`, `DATABASE_URL` and the optional `DEV_GUILD_ID`.
    ///
    /// # Errors
    /// Returns an error naming the first required variable that is missing, or if
    /// `DEV_GUILD_ID` is set to a non-empty value that is not a valid unsigned integer.
    pub fn from_env() -> Result<Self> {
        let discord_token = std::env::var("DISCORD_TOKEN").context("DISCORD_TOKEN is not set")?;
        let database_url = std::env::var("DATABASE_URL").context("DATABASE_URL is not set")?;
        let dev_guild_id = match std::env::var("DEV_GUILD_ID") {
            Ok(raw) if !raw.trim().is_empty() => Some(GuildId::new(
                raw.trim()
                    .parse()
                    .context("DEV_GUILD_ID must be a number")?,
            )),
            _ => None,
        };

        Ok(Self {
            discord_token,
            database_url,
            dev_guild_id,
        })
    }
}
