use crate::state::{Data, Error};

const GENERIC_FAILURE: &str = "Something went wrong while running that command. Try again in a moment, and tell a server admin if it keeps happening.";

/// Handles every error poise reports, so a failing command never leaves the person waiting.
///
/// An error returned by a command, or by a command's check, is logged in full and answered with a
/// short private message that hides the details. A check that simply said no (`Ok(false)`) has
/// already replied to the user, so nothing more is sent. Anything else, such as a bad argument,
/// goes to poise's own handler.
pub async fn on_error(error: poise::FrameworkError<'_, Data, Error>) {
    match error {
        poise::FrameworkError::Command { error, ctx, .. } => {
            tracing::error!(
                command = %ctx.command().qualified_name,
                error = format!("{error:#}"),
                "command failed"
            );
            tell_user(ctx).await;
        }
        poise::FrameworkError::CommandCheckFailed {
            error: Some(error),
            ctx,
            ..
        } => {
            tracing::error!(
                command = %ctx.command().qualified_name,
                error = format!("{error:#}"),
                "command check failed"
            );
            tell_user(ctx).await;
        }
        poise::FrameworkError::CommandCheckFailed { error: None, .. } => {}
        other => {
            if let Err(error) = poise::builtins::on_error(other).await {
                tracing::error!(%error, "could not report a framework error");
            }
        }
    }
}

/// Sends the generic failure message privately, ignoring a failure to send it.
///
/// The interaction may already have expired, and there is nothing more to do if so.
async fn tell_user(ctx: poise::Context<'_, Data, Error>) {
    let reply = poise::CreateReply::default()
        .content(GENERIC_FAILURE)
        .ephemeral(true);
    if let Err(error) = ctx.send(reply).await {
        tracing::warn!(%error, "could not tell the user a command failed");
    }
}
