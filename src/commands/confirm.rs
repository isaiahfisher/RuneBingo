use std::time::Duration;

use poise::serenity_prelude as serenity;
use serenity::{
    ButtonStyle, ComponentInteractionCollector, CreateActionRow, CreateAttachment, CreateButton,
    CreateInteractionResponse, CreateInteractionResponseMessage,
};

use crate::state::{Context, Error};

const CONFIRM_ID: &str = "confirm-yes";
const CANCEL_ID: &str = "confirm-no";
const CONFIRM_TIMEOUT: Duration = Duration::from_secs(120);

/// What a confirmation prompt says.
///
/// `unchanged` is the sentence shown after a cancel or a timeout, such as `Nothing was deleted.`,
/// and `working` replaces the prompt once the admin agrees, while the change is made.
pub(crate) struct Confirmation<'a> {
    pub(crate) prompt: String,
    pub(crate) confirm_label: &'a str,
    pub(crate) working: &'a str,
    pub(crate) unchanged: &'a str,
}

/// The message left after the prompt closes without agreement.
fn closing_text(timed_out: bool, unchanged: &str) -> String {
    let opening = if timed_out {
        "Timed out."
    } else {
        "Cancelled."
    };
    format!("{opening} {unchanged}")
}

/// Asks the person who ran the command, privately, to press a red confirm button or Cancel, and
/// returns whether they confirmed.
///
/// The prompt is edited to say what happened, and waiting longer than two minutes counts as
/// cancelling. Only the person who ran the command can answer it.
pub(crate) async fn confirm(
    ctx: Context<'_>,
    confirmation: Confirmation<'_>,
) -> Result<bool, Error> {
    confirm_with_picture(ctx, confirmation, None).await
}

/// Asks like [`confirm`], with a picture attached to the prompt, such as a preview of the
/// result. Answering the prompt removes the picture; after a timeout it stays under the closing
/// text.
pub(crate) async fn confirm_with_picture(
    ctx: Context<'_>,
    confirmation: Confirmation<'_>,
    picture: Option<CreateAttachment>,
) -> Result<bool, Error> {
    let buttons = vec![CreateActionRow::Buttons(vec![
        CreateButton::new(CONFIRM_ID)
            .label(confirmation.confirm_label)
            .style(ButtonStyle::Danger),
        CreateButton::new(CANCEL_ID).label("Cancel"),
    ])];
    let mut prompt = poise::CreateReply::default()
        .content(confirmation.prompt)
        .components(buttons)
        .ephemeral(true);
    if let Some(picture) = picture {
        prompt = prompt.attachment(picture);
    }
    let handle = ctx.send(prompt).await?;
    let message_id = handle.message().await?.id;

    let press = ComponentInteractionCollector::new(ctx)
        .message_id(message_id)
        .author_id(ctx.author().id)
        .timeout(CONFIRM_TIMEOUT)
        .await;

    let Some(press) = press else {
        handle
            .edit(
                ctx,
                poise::CreateReply::default()
                    .content(closing_text(true, confirmation.unchanged))
                    .components(Vec::new()),
            )
            .await?;
        return Ok(false);
    };

    let confirmed = press.data.custom_id == CONFIRM_ID;
    let text = if confirmed {
        confirmation.working.to_string()
    } else {
        closing_text(false, confirmation.unchanged)
    };
    press
        .create_response(
            ctx,
            CreateInteractionResponse::UpdateMessage(
                CreateInteractionResponseMessage::new()
                    .content(text)
                    .components(Vec::new()),
            ),
        )
        .await?;
    Ok(confirmed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_closing_text_says_whether_it_timed_out_or_was_cancelled() {
        assert_eq!(
            closing_text(true, "Nothing was deleted."),
            "Timed out. Nothing was deleted."
        );
        assert_eq!(
            closing_text(false, "Nothing was deleted."),
            "Cancelled. Nothing was deleted."
        );
    }
}
