use poise::serenity_prelude as serenity;

use crate::state::Error;

/// Logs every button press, menu choice and form sent to the bot, before any command handles it.
///
/// A control that shows "did not respond" in Discord either never reached the bot or reached it
/// and went unanswered. This line tells the two apart: if it is missing for a press, the press
/// never arrived.
pub async fn on_event(event: &serenity::FullEvent) -> Result<(), Error> {
    if let serenity::FullEvent::InteractionCreate { interaction } = event {
        match interaction {
            serenity::Interaction::Component(press) => tracing::info!(
                custom_id = %press.data.custom_id,
                message_id = %press.message.id,
                user_id = %press.user.id,
                "component interaction received"
            ),
            serenity::Interaction::Modal(form) => tracing::info!(
                custom_id = %form.data.custom_id,
                user_id = %form.user.id,
                "form submission received"
            ),
            _ => {}
        }
    }
    Ok(())
}
