use std::path::PathBuf;

use anyhow::{Context, Result, bail};
use poise::serenity_prelude::GuildId;

use crate::poller::PollerSettings;

/// Runtime configuration, read once at startup from environment variables.
///
/// `dev_guild_id` is optional: when set, slash commands are registered only to
/// that guild (Discord server), which makes them appear instantly while developing.
/// When absent, commands are registered globally.
pub struct Config {
    pub discord_token: String,
    pub database_url: String,
    pub dev_guild_id: Option<GuildId>,
    pub poller: Option<PollerSettings>,
    pub icon_cache: Option<PathBuf>,
    pub upload_dir: PathBuf,
}

/// Where uploaded images are kept when `UPLOAD_DIR` is not set.
const DEFAULT_UPLOAD_DIR: &str = "uploads";

/// Where item icons are cached when `ICON_CACHE_DIR` is not set.
const DEFAULT_ICON_CACHE: &str = "cache/icons";

/// Reads an optional whole-number setting within `min..=max`, falling back to `default` when it
/// is unset or blank.
fn bounded_setting(name: &str, default: usize, min: usize, max: usize) -> Result<usize> {
    let value = match std::env::var(name) {
        Ok(raw) if !raw.trim().is_empty() => raw
            .trim()
            .parse::<usize>()
            .with_context(|| format!("{name} must be a whole number"))?,
        _ => default,
    };
    if !(min..=max).contains(&value) {
        bail!("{name} must be between {min} and {max}");
    }
    Ok(value)
}

/// Reads an optional true/false setting, `default` when unset or blank.
fn flag(name: &str, default: bool) -> Result<bool> {
    match std::env::var(name) {
        Ok(raw) => match raw.trim().to_lowercase().as_str() {
            "" => Ok(default),
            "true" | "1" | "yes" => Ok(true),
            "false" | "0" | "no" => Ok(false),
            _ => bail!("{name} must be true or false"),
        },
        Err(_) => Ok(default),
    }
}

/// Reads the icon cache directory, or `None` when `ICONS_ENABLED` is `false`.
///
/// `ICON_CACHE_DIR` defaults to `cache/icons` under the working directory.
fn icon_cache() -> Result<Option<PathBuf>> {
    if !flag("ICONS_ENABLED", true)? {
        return Ok(None);
    }
    let dir = std::env::var("ICON_CACHE_DIR")
        .ok()
        .filter(|raw| !raw.trim().is_empty())
        .unwrap_or_else(|| DEFAULT_ICON_CACHE.to_string());
    Ok(Some(PathBuf::from(dir.trim())))
}

/// Reads the drop poller's settings, or `None` when `POLLER_ENABLED` is `false`.
///
/// `POLLER_MAX_PARALLEL` (players fetched at once) and `POLLER_REQUESTS_PER_10S` (request starts
/// in any ten seconds) both default to and cannot exceed 5, the most the bot sends to Jagex.
fn poller_settings() -> Result<Option<PollerSettings>> {
    if !flag("POLLER_ENABLED", true)? {
        return Ok(None);
    }
    let defaults = PollerSettings::default();
    Ok(Some(PollerSettings {
        max_parallel: bounded_setting("POLLER_MAX_PARALLEL", defaults.max_parallel, 1, 5)?,
        requests_per_window: bounded_setting(
            "POLLER_REQUESTS_PER_10S",
            defaults.requests_per_window,
            1,
            5,
        )?,
        window: defaults.window,
    }))
}

impl Config {
    /// Builds a `Config` from `DISCORD_TOKEN`, `DATABASE_URL`, the optional `DEV_GUILD_ID`,
    /// the optional poller settings, the optional icon settings and the optional `UPLOAD_DIR`.
    ///
    /// # Errors
    /// Returns an error naming the first required variable that is missing, if `DEV_GUILD_ID` is
    /// set to a non-empty value that is not a valid unsigned integer, or if a poller setting is
    /// not a valid value, or `ICONS_ENABLED` is not true or false.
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
            poller: poller_settings()?,
            icon_cache: icon_cache()?,
            upload_dir: PathBuf::from(
                std::env::var("UPLOAD_DIR")
                    .ok()
                    .map(|raw| raw.trim().to_string())
                    .filter(|raw| !raw.is_empty())
                    .unwrap_or_else(|| DEFAULT_UPLOAD_DIR.to_string()),
            ),
        })
    }
}
