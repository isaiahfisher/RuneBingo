mod commands;
mod config;
mod db;
mod poller;
mod runescape;
mod scoring;
mod services;
mod state;
mod wiki;

#[cfg(test)]
mod test_support;

use anyhow::Result;
use poise::serenity_prelude as serenity;

use crate::config::Config;
use crate::runescape::RunescapeClient;
use crate::state::Data;

/// The first command-line argument that runs the wiki item importer instead of the bot.
const IMPORT_WIKI_ITEMS: &str = "import-wiki-items";

/// Loads configuration, connects to Postgres, starts the drop poller unless it is turned off,
/// then starts the Discord bot.
///
/// Run as `rune_bingo import-wiki-items [OUTPUT]` instead to regenerate the item seed from the
/// RuneScape Wiki; that needs no configuration and never connects to Discord or the database.
///
/// `#[tokio::main]` turns this `async fn` into a normal `main` that boots the
/// tokio runtime and blocks on it until the bot stops.
#[tokio::main]
async fn main() -> Result<()> {
    dotenvy::dotenv().ok();
    tracing_subscriber::fmt::init();

    let mut args = std::env::args().skip(1);
    if args.next().as_deref() == Some(IMPORT_WIKI_ITEMS) {
        return wiki::import::run(args.next().map(std::path::PathBuf::from)).await;
    }

    let config = Config::from_env()?;
    let pool = db::connect(&config.database_url).await?;
    db::migrate(&pool).await?;
    let runescape = RunescapeClient::new()?;
    let dev_guild_id = config.dev_guild_id;
    match config.poller {
        Some(settings) => {
            let poller = poller::Poller::new(
                poller::live::PgPollStore { pool: pool.clone() },
                poller::live::ApiEventSource {
                    client: runescape.clone(),
                },
                settings,
            );
            tokio::spawn(poller::run(poller));
        }
        None => tracing::info!("drop poller is off (POLLER_ENABLED=false)"),
    }

    let framework = poise::Framework::builder()
        .options(poise::FrameworkOptions {
            commands: commands::all(),
            on_error: |error| Box::pin(commands::errors::on_error(error)),
            event_handler: |_framework, event| Box::pin(commands::events::on_event(event)),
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
