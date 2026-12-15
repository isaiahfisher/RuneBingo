use crate::state::{Context, Error};

/// Replies with "Pong!" so you can confirm the bot is online and responding.
#[poise::command(slash_command)]
pub async fn ping(ctx: Context<'_>) -> Result<(), Error> {
    ctx.say("Pong!").await?;
    Ok(())
}
