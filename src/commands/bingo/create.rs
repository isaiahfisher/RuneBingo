use chrono::Utc;

use crate::commands::bingo::new_bingo::{BingoInput, build_new_bingo};
use crate::commands::bingo::summary::created_message;
use crate::commands::common::{guild_id_of, reply_private};
use crate::commands::create_wizard::{self, CreateDraft};
use crate::db::bingos::{self, CreateOutcome};
use crate::state::{Context, Error};

/// The core answers given to `/bingo create`, when all five are there.
///
/// Giving all of them is what lets the command skip the wizard. The fees and the team size are
/// extras and never decide it, since leaving them out means a free bingo with no team limit.
fn complete_input<'a>(
    name: Option<&'a str>,
    start: Option<&'a str>,
    end: Option<&'a str>,
    rows: Option<i32>,
    columns: Option<i32>,
) -> Option<(&'a str, &'a str, &'a str, i32, i32)> {
    Some((name?, start?, end?, rows?, columns?))
}

/// Creates a bingo that runs from one daily reset to another.
///
/// Give the name, start, end, rows and columns to create it in one step, with the fees and the
/// team size as optional extras. Leave any of those five out and a guided form opens instead,
/// pre-filled with what you did give, followed by a summary you confirm with a button. Dates are
/// `YYYY-MM-DD` and always mean 00:00 UTC, RuneScape's reset. The bingo ends at the start of the
/// end date. Fees accept abbreviations such as `5m` and `500k`. The team size is the most
/// players a team may hold, and leaving it out means no limit.
#[allow(clippy::too_many_arguments)]
#[poise::command(
    slash_command,
    guild_only,
    check = "crate::commands::access::bingo_admin"
)]
pub async fn create(
    ctx: Context<'_>,
    #[description = "Name of the bingo, unique on this server"] name: Option<String>,
    #[description = "First day, as YYYY-MM-DD (starts at reset, 00:00 UTC)"] start: Option<String>,
    #[description = "End day, as YYYY-MM-DD (ends at reset, 00:00 UTC)"] end: Option<String>,
    #[description = "Number of board rows"]
    #[min = 1]
    rows: Option<i32>,
    #[description = "Number of board columns"]
    #[min = 1]
    columns: Option<i32>,
    #[description = "Entry fee for clan members, like 5m or 500k. Leave out for free"]
    member_fee: Option<String>,
    #[description = "Entry fee for guests, like 5m or 500k. Leave out for free"] guest_fee: Option<
        String,
    >,
    #[description = "Most players per team. Leave out for no limit"]
    #[min = 1]
    team_size: Option<i32>,
) -> Result<(), Error> {
    let guild_id = guild_id_of(ctx)?;

    let Some((name, start, end, rows, columns)) = complete_input(
        name.as_deref(),
        start.as_deref(),
        end.as_deref(),
        rows,
        columns,
    ) else {
        let draft = CreateDraft {
            name: name.unwrap_or_default(),
            start: start.unwrap_or_default(),
            end: end.unwrap_or_default(),
            rows: rows.map(|rows| rows.to_string()).unwrap_or_default(),
            columns: columns
                .map(|columns| columns.to_string())
                .unwrap_or_default(),
            member_fee: member_fee.unwrap_or_default(),
            guest_fee: guest_fee.unwrap_or_default(),
            team_size: team_size.map(|size| size.to_string()).unwrap_or_default(),
        };
        return create_wizard::run(ctx, guild_id, draft).await;
    };

    let input = BingoInput {
        name,
        start,
        end,
        board_rows: rows,
        board_columns: columns,
        member_fee: member_fee.as_deref(),
        guest_fee: guest_fee.as_deref(),
        team_size,
    };
    let new = match build_new_bingo(guild_id, &input, Utc::now()) {
        Ok(new) => new,
        Err(message) => return reply_private(ctx, message).await,
    };

    match bingos::create(&ctx.data().db, &new).await? {
        CreateOutcome::Created(bingo) => {
            ctx.say(created_message(&bingo)).await?;
            Ok(())
        }
        CreateOutcome::NameTaken => {
            reply_private(
                ctx,
                format!("This server already has a bingo named **{}**.", new.name),
            )
            .await
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_five_core_answers_skip_the_wizard() {
        assert_eq!(
            complete_input(
                Some("Winter"),
                Some("2026-12-03"),
                Some("2027-01-03"),
                Some(3),
                Some(5)
            ),
            Some(("Winter", "2026-12-03", "2027-01-03", 3, 5))
        );
    }

    #[test]
    fn any_missing_core_answer_opens_the_wizard() {
        let (n, s, e) = (Some("Winter"), Some("2026-12-03"), Some("2027-01-03"));
        assert_eq!(complete_input(None, s, e, Some(3), Some(5)), None);
        assert_eq!(complete_input(n, None, e, Some(3), Some(5)), None);
        assert_eq!(complete_input(n, s, None, Some(3), Some(5)), None);
        assert_eq!(complete_input(n, s, e, None, Some(5)), None);
        assert_eq!(complete_input(n, s, e, Some(3), None), None);
    }
}
