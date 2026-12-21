mod assets;
mod commands;
mod config;
mod db;
mod icons;
mod payout;
mod poller;
mod render;
mod runescape;
mod scoring;
mod services;
mod state;
mod wiki;

#[cfg(test)]
mod test_support;

use std::sync::Arc;

use anyhow::Result;
use poise::serenity_prelude as serenity;

use crate::assets::store::AssetFiles;
use crate::config::Config;
use crate::icons::live::{IconService, keep_warm};
use crate::render::service::BoardRenderer;
use crate::runescape::RunescapeClient;
use crate::state::Data;

/// The first command-line argument that runs the wiki item importer instead of the bot.
const IMPORT_WIKI_ITEMS: &str = "import-wiki-items";

/// Loads configuration, connects to Postgres, starts the drop poller and the icon cache unless
/// they are turned off, then starts the Discord bot.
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
    let icons = match &config.icon_cache {
        Some(dir) => {
            let service = IconService::open(dir)?;
            tokio::spawn(keep_warm(Arc::clone(&service), pool.clone()));
            Some(service)
        }
        None => {
            tracing::info!("item icons are off (ICONS_ENABLED=false)");
            None
        }
    };
    let renderer = Arc::new(BoardRenderer::new(icons));
    let assets = Arc::new(AssetFiles::open(&config.upload_dir)?);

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
                    renderer,
                    assets,
                    dev_guild_id,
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
