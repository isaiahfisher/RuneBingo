mod commands;
mod config;
mod db;
mod runescape;
mod state;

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
    let http = reqwest::Client::new();
    let dev_guild_id = config.dev_guild_id;

    let framework = poise::Framework::builder()
        .options(poise::FrameworkOptions {
            commands: commands::all(),
            ..Default::default()
        })
        .setup(move |ctx, ready, framework| {
            Box::pin(async move {
                tracing::info!("logged in as {}", ready.user.name);
                match dev_guild_id {
                    Some(guild_id) => {
                        poise::builtins::register_in_guild(
                            ctx,
                            &framework.options().commands,
                            guild_id,
                        )
                        .await?;
                    }
                    None => {
                        poise::builtins::register_globally(ctx, &framework.options().commands)
                            .await?;
                    }
                }
                Ok(Data {
                    db: pool,
                    runescape: RunescapeClient::new(http),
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
