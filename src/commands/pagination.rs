use std::time::Duration;

use anyhow::Result;
use poise::serenity_prelude as serenity;
use serenity::{
    ComponentInteractionCollector, CreateActionRow, CreateButton, CreateEmbed,
    CreateInteractionResponse, CreateInteractionResponseMessage,
};

use crate::commands::common::{Responder, close_message};
use crate::state::{Context, Error};

const PREVIOUS: &str = "page-previous";
const NEXT: &str = "page-next";
const IDLE_TIMEOUT: Duration = Duration::from_secs(300);

/// One rendered page of a paged reply, plus how many pages exist in total.
pub struct PageView {
    pub embed: CreateEmbed,
    pub total_pages: i64,
}

/// How many pages `total` rows take at `per_page` rows each. There is always at least one page,
/// so an empty result still has a page 0 to show.
pub fn page_count(total: i64, per_page: i64) -> i64 {
    ((total + per_page - 1) / per_page).max(1)
}

/// Pulls a page number into the range `0..total_pages`.
pub fn clamp_page(page: i64, total_pages: i64) -> i64 {
    page.clamp(0, total_pages - 1)
}

/// Buttons for stepping between pages, or nothing when everything fits on one page.
pub fn page_buttons(page: i64, total_pages: i64) -> Vec<CreateActionRow> {
    if total_pages <= 1 {
        return Vec::new();
    }
    vec![CreateActionRow::Buttons(vec![
        CreateButton::new(PREVIOUS)
            .label("Previous")
            .disabled(page <= 0),
        CreateButton::new(NEXT)
            .label("Next")
            .disabled(page >= total_pages - 1),
    ])]
}

/// Sends an ephemeral paged embed and keeps it responsive to Previous and Next presses.
///
/// `load` renders one page by number and is called again on every press, so each page reflects
/// the database at that moment. Only the person who ran the command can use the buttons. After
/// five idle minutes the buttons are removed and the last page stays visible.
///
/// # Errors
/// Returns an error if `load` fails or Discord rejects a message.
pub async fn paged_reply<Load, Loading>(ctx: Context<'_>, load: Load) -> Result<(), Error>
where
    Load: Fn(i64) -> Loading,
    Loading: Future<Output = Result<PageView>> + Send,
{
    let mut page = 0;
    let mut view = load(page).await?;
    let reply = ctx
        .send(
            poise::CreateReply::default()
                .embed(view.embed.clone())
                .components(page_buttons(page, view.total_pages))
                .ephemeral(true),
        )
        .await?;

    if view.total_pages <= 1 {
        return Ok(());
    }

    let message_id = reply.message().await?.id;
    let mut last = None;
    while let Some(press) = ComponentInteractionCollector::new(ctx)
        .message_id(message_id)
        .author_id(ctx.author().id)
        .timeout(IDLE_TIMEOUT)
        .await
    {
        last = Some(Responder::Component(Box::new(press.clone())));
        match press.data.custom_id.as_str() {
            PREVIOUS => page -= 1,
            NEXT => page += 1,
            _ => {}
        }

        page = page.max(0);
        view = load(page).await?;
        if page >= view.total_pages {
            page = clamp_page(page, view.total_pages);
            view = load(page).await?;
        }

        press
            .create_response(
                ctx,
                CreateInteractionResponse::UpdateMessage(
                    CreateInteractionResponseMessage::new()
                        .embed(view.embed.clone())
                        .components(page_buttons(page, view.total_pages)),
                ),
            )
            .await?;
    }

    close_message(ctx, &reply, last.as_ref(), view.embed).await;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_empty_result_still_has_one_page() {
        assert_eq!(page_count(0, 10), 1);
    }

    #[test]
    fn pages_round_up() {
        assert_eq!(page_count(10, 10), 1);
        assert_eq!(page_count(11, 10), 2);
        assert_eq!(page_count(25, 25), 1);
        assert_eq!(page_count(26, 25), 2);
    }

    #[test]
    fn clamping_keeps_the_page_in_range() {
        assert_eq!(clamp_page(-1, 4), 0);
        assert_eq!(clamp_page(2, 4), 2);
        assert_eq!(clamp_page(9, 4), 3);
        assert_eq!(clamp_page(0, 1), 0);
    }

    #[test]
    fn a_single_page_has_no_buttons() {
        assert!(page_buttons(0, 1).is_empty());
        assert_eq!(page_buttons(0, 2).len(), 1);
    }
}
