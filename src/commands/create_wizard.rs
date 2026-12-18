use std::time::{Duration, Instant};

use chrono::{DateTime, Utc};
use poise::Modal;
use poise::futures_util::StreamExt;
use poise::serenity_prelude as serenity;
use serenity::{
    ButtonStyle, Colour, ComponentInteraction, ComponentInteractionCollector, CreateActionRow,
    CreateButton, CreateEmbed, CreateInteractionResponse, CreateInteractionResponseMessage,
    ModalInteraction, ModalInteractionCollector,
};

use crate::commands::bingo::new_bingo::{BingoInput, build_new_bingo};
use crate::commands::bingo::summary::{created_message, fee_summary};
use crate::db::bingos::{self, CreateOutcome, NewBingo};
use crate::state::{Context, Error};

const EDIT_DETAILS: &str = "create-edit-details";
const EDIT_FEES: &str = "create-edit-fees";
const CREATE: &str = "create-confirm";
const CANCEL: &str = "create-cancel";
const DETAILS_FORM: &str = "create-details-form";
const FEES_FORM: &str = "create-fees-form";

const IDLE_TIMEOUT: Duration = Duration::from_secs(600);
const MAX_LIFETIME: Duration = Duration::from_secs(14 * 60);

/// Something the person did on the summary: pressed a button, or sent one of its forms.
enum Event {
    Press(Box<ComponentInteraction>),
    Form(Box<ModalInteraction>),
}

/// The form for the bingo's name, dates and board size.
///
/// Every field is optional so that a field left blank is reported by the checks, with a message
/// naming it, and a half-finished form is never thrown away. Labels stay under Discord's
/// 45 character limit.
#[derive(Debug, Default, poise::Modal)]
#[name = "Create a bingo"]
struct DetailsForm {
    #[name = "Name"]
    #[placeholder = "Winter Bingo"]
    #[max_length = 100]
    name: Option<String>,
    #[name = "Start date (starts 00:00 UTC)"]
    #[placeholder = "YYYY-MM-DD"]
    #[max_length = 10]
    start: Option<String>,
    #[name = "End date (ends 00:00 UTC, not included)"]
    #[placeholder = "YYYY-MM-DD"]
    #[max_length = 10]
    end: Option<String>,
    #[name = "Board rows"]
    #[placeholder = "3"]
    #[max_length = 6]
    rows: Option<String>,
    #[name = "Board columns"]
    #[placeholder = "3"]
    #[max_length = 6]
    columns: Option<String>,
}

/// The form for the two entry fees and the team size. Blank fees mean free and a blank team size
/// means no limit.
#[derive(Debug, Default, poise::Modal)]
#[name = "Entry fees and team size"]
struct FeesForm {
    #[name = "Clan member fee"]
    #[placeholder = "5m, 500k, 1.5m or 5000000. Blank for free"]
    #[max_length = 20]
    member_fee: Option<String>,
    #[name = "Guest fee"]
    #[placeholder = "5m, 500k, 1.5m or 5000000. Blank for free"]
    #[max_length = 20]
    guest_fee: Option<String>,
    #[name = "Team size (players per team)"]
    #[placeholder = "4. Blank for no limit"]
    #[max_length = 6]
    team_size: Option<String>,
}

/// Everything entered for a new bingo so far, as the text the person typed.
///
/// Nothing is parsed until [`CreateDraft::validate`], so a typo never loses the other answers.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct CreateDraft {
    pub name: String,
    pub start: String,
    pub end: String,
    pub rows: String,
    pub columns: String,
    pub member_fee: String,
    pub guest_fee: String,
    pub team_size: String,
}

/// The text of a form field, or nothing if it was left blank.
fn non_blank(value: &str) -> Option<String> {
    let value = value.trim();
    (!value.is_empty()).then(|| value.to_string())
}

impl CreateDraft {
    /// Checks every answer and turns the draft into a [`NewBingo`], or explains the first problem
    /// in words meant for the person who typed it.
    pub fn validate(&self, guild_id: i64, now: DateTime<Utc>) -> Result<NewBingo, String> {
        for (label, value) in [
            ("The name", &self.name),
            ("The start date", &self.start),
            ("The end date", &self.end),
            ("The number of rows", &self.rows),
            ("The number of columns", &self.columns),
        ] {
            if value.trim().is_empty() {
                return Err(format!("{label} is missing."));
            }
        }

        let whole_number = |label: &str, value: &str| {
            value
                .trim()
                .parse::<i32>()
                .map_err(|_| format!("{label} must be a whole number, like 3."))
        };
        let board_rows = whole_number("The number of rows", &self.rows)?;
        let board_columns = whole_number("The number of columns", &self.columns)?;

        let team_size = match non_blank(&self.team_size) {
            Some(text) => Some(
                text.parse::<i32>()
                    .ok()
                    .filter(|size| *size >= 1)
                    .ok_or_else(|| {
                        "The team size must be a whole number of at least 1.".to_string()
                    })?,
            ),
            None => None,
        };
        let member_fee = non_blank(&self.member_fee);
        let guest_fee = non_blank(&self.guest_fee);
        build_new_bingo(
            guild_id,
            &BingoInput {
                name: &self.name,
                start: &self.start,
                end: &self.end,
                board_rows,
                board_columns,
                member_fee: member_fee.as_deref(),
                guest_fee: guest_fee.as_deref(),
                team_size,
            },
            now,
        )
    }

    /// The details form filled in with what has been entered, leaving blanks empty.
    fn details_form(&self) -> DetailsForm {
        DetailsForm {
            name: non_blank(&self.name),
            start: non_blank(&self.start),
            end: non_blank(&self.end),
            rows: non_blank(&self.rows),
            columns: non_blank(&self.columns),
        }
    }

    /// The fees form filled in with what has been entered.
    fn fees_form(&self) -> FeesForm {
        FeesForm {
            member_fee: non_blank(&self.member_fee),
            guest_fee: non_blank(&self.guest_fee),
            team_size: non_blank(&self.team_size),
        }
    }

    /// Replaces the details with the submitted form.
    fn apply_details(&mut self, form: DetailsForm) {
        self.name = form.name.unwrap_or_default().trim().to_string();
        self.start = form.start.unwrap_or_default().trim().to_string();
        self.end = form.end.unwrap_or_default().trim().to_string();
        self.rows = form.rows.unwrap_or_default().trim().to_string();
        self.columns = form.columns.unwrap_or_default().trim().to_string();
    }

    /// Replaces the fees with the submitted form.
    fn apply_fees(&mut self, form: FeesForm) {
        self.member_fee = form.member_fee.unwrap_or_default().trim().to_string();
        self.guest_fee = form.guest_fee.unwrap_or_default().trim().to_string();
        self.team_size = form.team_size.unwrap_or_default().trim().to_string();
    }
}

/// The text shown on the summary screen: what was understood, or what is wrong.
///
/// `notice` is an extra line from the last action, such as a name already being taken.
fn summary_text(
    draft: &CreateDraft,
    checked: &Result<NewBingo, String>,
    notice: Option<&str>,
) -> String {
    let mut text = match checked {
        Ok(new) => {
            let fees = fee_summary_for(new);
            let teams = team_size_text(new.team_size);
            format!(
                "**{}**\nStarts <t:{}:F>\nEnds <t:{}:F>\nBoard: {} rows x {} columns\nEntry fee: {fees}\nTeam size: {teams}",
                new.name,
                new.starts_at.timestamp(),
                new.ends_at.timestamp(),
                new.board_rows,
                new.board_columns,
            )
        }
        Err(message) => format!(
            "{message}\n\nPress **Edit details** or **Fees and team size** to fix it.\n\n\
             Name: {}\nStart: {}\nEnd: {}\nRows: {}\nColumns: {}\nMember fee: {}\nGuest fee: {}\nTeam size: {}",
            shown(&draft.name),
            shown(&draft.start),
            shown(&draft.end),
            shown(&draft.rows),
            shown(&draft.columns),
            shown(&draft.member_fee),
            shown(&draft.guest_fee),
            shown(&draft.team_size),
        ),
    };

    if let Some(notice) = notice {
        text.push_str(&format!("\n\n{notice}"));
    }
    text
}

/// The team size in words: the number of players, or no limit.
fn team_size_text(team_size: Option<i32>) -> String {
    match team_size {
        Some(size) => format!("{size} players per team"),
        None => "no limit".to_string(),
    }
}

/// A typed answer for display, with a dash for a blank one.
fn shown(value: &str) -> &str {
    if value.trim().is_empty() { "-" } else { value }
}

/// The fees of a bingo about to be created, in words.
fn fee_summary_for(new: &NewBingo) -> String {
    fee_summary(new.member_fee, new.guest_fee).unwrap_or_else(|| "free".to_string())
}

/// The summary embed and its buttons for the current state of the draft.
fn screen(
    draft: &CreateDraft,
    guild_id: i64,
    notice: Option<&str>,
) -> (CreateEmbed, Vec<CreateActionRow>) {
    let checked = draft.validate(guild_id, Utc::now());
    let valid = checked.is_ok();

    let embed = CreateEmbed::new()
        .title(if valid {
            "Create this bingo?"
        } else {
            "Check your details"
        })
        .description(summary_text(draft, &checked, notice))
        .colour(if valid {
            Colour::DARK_GREEN
        } else {
            Colour::ORANGE
        });

    let rows = vec![CreateActionRow::Buttons(vec![
        CreateButton::new(CREATE)
            .label("Create")
            .style(ButtonStyle::Success)
            .disabled(!valid),
        CreateButton::new(EDIT_DETAILS).label("Edit details"),
        CreateButton::new(EDIT_FEES).label("Fees and team size"),
        CreateButton::new(CANCEL)
            .label("Cancel")
            .style(ButtonStyle::Danger),
    ])];

    (embed, rows)
}

/// Applies a sent form to the draft.
///
/// # Errors
/// Returns a message for the person if the form could not be read.
fn apply_form(draft: &mut CreateDraft, form: &ModalInteraction) -> Result<(), &'static str> {
    match form.data.custom_id.as_str() {
        DETAILS_FORM => draft.apply_details(DetailsForm::parse(form.data.clone())?),
        FEES_FORM => draft.apply_fees(FeesForm::parse(form.data.clone())?),
        _ => {}
    }
    Ok(())
}

/// A one-message embed with no buttons, shown when the wizard ends.
fn closing(title: &str, message: &str) -> CreateEmbed {
    CreateEmbed::new().title(title).description(message)
}

/// Guides a person through creating a bingo with a form and a summary screen.
///
/// The details form opens straight from the command, pre-filled with whatever options were
/// supplied. The summary then shows what was understood, with Create, Edit details, Fees and
/// team size, and Cancel buttons. Nothing is saved until Create. The wizard ends after ten idle
/// minutes, or fourteen minutes in total, which is as long as Discord lets the bot keep editing
/// the message.
///
/// The edit buttons open their forms without waiting for them. A sent form arrives as its own
/// event and a dismissed one never does, so closing a form never stops the buttons answering.
///
/// # Errors
/// Returns an error if Discord rejects a message or the database fails.
pub async fn run(ctx: Context<'_>, guild_id: i64, mut draft: CreateDraft) -> Result<(), Error> {
    let Context::Application(application) = ctx else {
        anyhow::bail!("the bingo wizard needs a slash command");
    };

    let Some(form) =
        poise::execute_modal(application, Some(draft.details_form()), Some(IDLE_TIMEOUT)).await?
    else {
        return Ok(());
    };
    draft.apply_details(form);

    let started = Instant::now();
    let mut notice: Option<String> = None;

    let (embed, rows) = screen(&draft, guild_id, notice.as_deref());
    let reply = ctx
        .send(
            poise::CreateReply::default()
                .embed(embed)
                .components(rows)
                .ephemeral(true),
        )
        .await?;
    let message_id = reply.message().await?.id;
    let author = ctx.author().id;
    let mut presses = Box::pin(
        ComponentInteractionCollector::new(ctx)
            .message_id(message_id)
            .author_id(author)
            .stream(),
    );
    let mut forms = Box::pin(
        ModalInteractionCollector::new(ctx)
            .message_id(message_id)
            .author_id(author)
            .stream(),
    );

    loop {
        let remaining = MAX_LIFETIME.saturating_sub(started.elapsed());
        if remaining.is_zero() {
            break;
        }
        let event = tokio::select! {
            press = presses.next() => press.map(|press| Event::Press(Box::new(press))),
            form = forms.next() => form.map(|form| Event::Form(Box::new(form))),
            () = tokio::time::sleep(remaining.min(IDLE_TIMEOUT)) => None,
        };
        let Some(event) = event else {
            break;
        };
        notice = None;

        let press = match event {
            Event::Form(form) => {
                if let Err(message) = apply_form(&mut draft, &form) {
                    notice = Some(message.to_string());
                }
                form.create_response(ctx, CreateInteractionResponse::Acknowledge)
                    .await?;
                let (embed, rows) = screen(&draft, guild_id, notice.as_deref());
                reply
                    .edit(
                        ctx,
                        poise::CreateReply::default().embed(embed).components(rows),
                    )
                    .await?;
                continue;
            }
            Event::Press(press) => press,
        };

        match press.data.custom_id.as_str() {
            EDIT_DETAILS => {
                press
                    .create_response(
                        ctx,
                        DetailsForm::create(Some(draft.details_form()), DETAILS_FORM.to_string()),
                    )
                    .await?;
                continue;
            }
            EDIT_FEES => {
                press
                    .create_response(
                        ctx,
                        FeesForm::create(Some(draft.fees_form()), FEES_FORM.to_string()),
                    )
                    .await?;
                continue;
            }
            CANCEL => {
                press
                    .create_response(
                        ctx,
                        CreateInteractionResponse::UpdateMessage(
                            CreateInteractionResponseMessage::new()
                                .embed(closing("Cancelled", "No bingo was created."))
                                .components(Vec::new()),
                        ),
                    )
                    .await?;
                return Ok(());
            }
            CREATE => match draft.validate(guild_id, Utc::now()) {
                Ok(new) => match bingos::create(&ctx.data().db, &new).await? {
                    CreateOutcome::Created(bingo) => {
                        press
                            .create_response(
                                ctx,
                                CreateInteractionResponse::UpdateMessage(
                                    CreateInteractionResponseMessage::new()
                                        .embed(closing(
                                            "Bingo created",
                                            &format!("**{}** is ready.", bingo.name),
                                        ))
                                        .components(Vec::new()),
                                ),
                            )
                            .await?;
                        ctx.send(poise::CreateReply::default().content(created_message(&bingo)))
                            .await?;
                        return Ok(());
                    }
                    CreateOutcome::NameTaken => {
                        notice = Some(format!(
                            "This server already has a bingo named **{}**. Press **Edit details** to choose another name.",
                            new.name
                        ));
                        press
                            .create_response(ctx, CreateInteractionResponse::Acknowledge)
                            .await?;
                    }
                },
                Err(message) => {
                    notice = Some(message);
                    press
                        .create_response(ctx, CreateInteractionResponse::Acknowledge)
                        .await?;
                }
            },
            _ => {
                press
                    .create_response(ctx, CreateInteractionResponse::Acknowledge)
                    .await?;
            }
        }

        let (embed, rows) = screen(&draft, guild_id, notice.as_deref());
        reply
            .edit(
                ctx,
                poise::CreateReply::default().embed(embed).components(rows),
            )
            .await?;
    }

    reply
        .edit(
            ctx,
            poise::CreateReply::default()
                .embed(closing(
                    "Timed out",
                    "The wizard ended. No bingo was created.",
                ))
                .components(Vec::new()),
        )
        .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    type Clearer = fn(&mut CreateDraft);

    fn now() -> DateTime<Utc> {
        "2026-12-01T15:30:00Z".parse().unwrap()
    }

    fn complete() -> CreateDraft {
        CreateDraft {
            name: "Winter".to_string(),
            start: "2026-12-03".to_string(),
            end: "2027-01-03".to_string(),
            rows: "3".to_string(),
            columns: "5".to_string(),
            member_fee: String::new(),
            guest_fee: String::new(),
            team_size: String::new(),
        }
    }

    #[test]
    fn blank_fees_are_free() {
        let mut draft = complete();
        draft.member_fee = "  ".to_string();

        let new = draft.validate(7, now()).unwrap();

        assert_eq!((new.member_fee, new.guest_fee), (0, 0));
    }

    #[test]
    fn a_complete_draft_becomes_a_new_bingo() {
        let new = complete().validate(7, now()).unwrap();

        assert_eq!(new.name, "Winter");
        assert_eq!((new.board_rows, new.board_columns), (3, 5));
        assert_eq!((new.member_fee, new.guest_fee), (0, 0));
        assert_eq!(new.guild_id, 7);
    }

    #[test]
    fn fees_typed_as_abbreviations_are_read() {
        let mut draft = complete();
        draft.member_fee = "500k".to_string();
        draft.guest_fee = " 1.5M ".to_string();

        let new = draft.validate(7, now()).unwrap();

        assert_eq!((new.member_fee, new.guest_fee), (500_000, 1_500_000));
    }

    #[test]
    fn a_missing_field_is_named_in_the_error() {
        let cases: [(Clearer, &str); 5] = [
            (|d| d.name.clear(), "The name is missing."),
            (|d| d.start.clear(), "The start date is missing."),
            (|d| d.end.clear(), "The end date is missing."),
            (|d| d.rows.clear(), "The number of rows is missing."),
            (|d| d.columns.clear(), "The number of columns is missing."),
        ];

        for (clear, expected) in cases {
            let mut draft = complete();
            clear(&mut draft);
            assert_eq!(draft.validate(7, now()).unwrap_err(), expected);
        }
    }

    #[test]
    fn a_board_size_that_is_not_a_number_is_explained() {
        let mut draft = complete();
        draft.rows = "three".to_string();
        assert!(
            draft
                .validate(7, now())
                .unwrap_err()
                .contains("rows must be a whole number")
        );

        let mut draft = complete();
        draft.columns = "2.5".to_string();
        assert!(
            draft
                .validate(7, now())
                .unwrap_err()
                .contains("columns must be a whole number")
        );

        let mut draft = complete();
        draft.rows = "0".to_string();
        assert!(draft.validate(7, now()).is_err());
    }

    #[test]
    fn the_shared_checks_still_apply() {
        let mut draft = complete();
        draft.end = "2026-12-03".to_string();
        assert!(
            draft
                .validate(7, now())
                .unwrap_err()
                .contains("after the start")
        );

        let mut draft = complete();
        draft.guest_fee = "lots".to_string();
        assert!(
            draft
                .validate(7, now())
                .unwrap_err()
                .starts_with("The guest fee:")
        );
    }

    #[test]
    fn forms_are_prefilled_with_only_what_was_entered() {
        let draft = CreateDraft {
            name: "Winter".to_string(),
            ..CreateDraft::default()
        };

        let form = draft.details_form();

        assert_eq!(form.name.as_deref(), Some("Winter"));
        assert_eq!(form.start, None);
        assert_eq!(form.rows, None);
    }

    #[test]
    fn submitted_forms_replace_the_draft_and_trim_blanks() {
        let mut draft = complete();

        draft.apply_details(DetailsForm {
            name: Some("  Spring  ".to_string()),
            start: Some("2027-03-01".to_string()),
            end: None,
            rows: Some("4".to_string()),
            columns: Some("4".to_string()),
        });
        draft.apply_fees(FeesForm {
            member_fee: Some(" 2m ".to_string()),
            guest_fee: None,
            team_size: Some(" 4 ".to_string()),
        });

        assert_eq!(draft.name, "Spring");
        assert_eq!(draft.end, "");
        assert_eq!(draft.member_fee, "2m");
        assert_eq!(draft.guest_fee, "");
        assert_eq!(draft.team_size, "4");
    }

    #[test]
    fn the_summary_describes_a_valid_bingo_and_its_fee() {
        let mut draft = complete();
        draft.guest_fee = "5m".to_string();
        let checked = draft.validate(7, now());

        let text = summary_text(&draft, &checked, None);

        assert!(text.contains("**Winter**"));
        assert!(text.contains("3 rows x 5 columns"));
        assert!(text.contains("Guest: 5,000,000 gp"));
    }

    #[test]
    fn the_summary_of_a_free_bingo_says_free() {
        let draft = complete();
        let checked = draft.validate(7, now());

        assert!(summary_text(&draft, &checked, None).contains("Entry fee: free"));
    }

    #[test]
    fn the_summary_of_a_bad_draft_gives_the_error_and_echoes_the_answers() {
        let mut draft = complete();
        draft.start = "soon".to_string();
        draft.guest_fee.clear();
        let checked = draft.validate(7, now());

        let text = summary_text(&draft, &checked, None);

        assert!(text.contains("is not a date"));
        assert!(text.contains("Start: soon"));
        assert!(text.contains("Guest fee: -"));
    }

    #[test]
    fn a_notice_is_added_at_the_end() {
        let draft = complete();
        let checked = draft.validate(7, now());

        let text = summary_text(&draft, &checked, Some("Name taken."));

        assert!(text.ends_with("\n\nName taken."));
    }

    #[test]
    fn a_blank_team_size_means_no_limit_and_a_number_is_kept() {
        let mut draft = complete();
        assert_eq!(draft.validate(7, now()).unwrap().team_size, None);

        draft.team_size = " 4 ".to_string();
        assert_eq!(draft.validate(7, now()).unwrap().team_size, Some(4));
    }

    #[test]
    fn a_team_size_that_is_not_a_positive_whole_number_is_refused() {
        for bad in ["0", "-2", "four", "2.5"] {
            let mut draft = complete();
            draft.team_size = bad.to_string();

            assert_eq!(
                draft.validate(7, now()),
                Err("The team size must be a whole number of at least 1.".to_string()),
                "{bad}"
            );
        }
    }

    #[test]
    fn the_summary_states_the_team_size_or_that_there_is_no_limit() {
        let mut draft = complete();
        let unlimited = summary_text(&draft, &draft.validate(7, now()), None);
        draft.team_size = "4".to_string();
        let sized = summary_text(&draft, &draft.validate(7, now()), None);

        assert!(unlimited.contains("Team size: no limit"));
        assert!(sized.contains("Team size: 4 players per team"));
    }
}
