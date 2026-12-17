mod commands;
mod config;
mod db;
mod runescape;
mod services;
mod state;

#[cfg(test)]
mod test_support;

use anyhow::Result;
use poise::serenity_prelude as serenity;

use crate::config::Config;
use crate::runescape::RunescapeClient;
use crate::state::Data;

/// Loads configuration, connects to Postgres, then starts the Discord bot.
///
/// `#[tokio::main]` turns this `async fn` into a normal `main` that boots the
/// tokio runtime and blocks on it until the bot stops.
#[tokio::main]
async fn main() -> Result<()> {
    dotenvy::dotenv().ok();
    tracing_subscriber::fmt::init();

    let config = Config::from_env()?;
    let pool = db::connect(&config.database_url).await?;
    db::migrate(&pool).await?;
    let runescape = RunescapeClient::new()?;
    let dev_guild_id = config.dev_guild_id;

    let framework = poise::Framework::builder()
        .options(poise::FrameworkOptions {
            commands: commands::all(),
            on_error: |error| Box::pin(commands::errors::on_error(error)),
            ..Default::default()
        })
        .setup(move |ctx, ready, framework| {
            Box::pin(async move {
                tracing::info!("logged in as {}", ready.user.name);
                commands::register(ctx, &framework.options().commands, dev_guild_id).await?;
                Ok(Data {
                    db: pool,
                    runescape,
                })
            })
        })
        .build();

    let mut client = serenity::ClientBuilder::new(
        config.discord_token,
        serenity::GatewayIntents::non_privileged(),
    )
    .framework(framework)
    .await?;

    client.start().await?;
    Ok(())
}
