use poise::serenity_prelude as serenity;
use serenity::{
    CreateAutocompleteResponse, CreateEmbed, CreateEmbedFooter, ResolvedOption, ResolvedValue,
};

use crate::commands::common::{
    autocomplete_bingo_name, find_active_participant_or_reply, find_bingo_or_reply,
    find_participant_or_reply, guild_id_of, plural, reply_private, suggestions,
};
use crate::commands::help::group_help;
use crate::commands::pagination::{PageView, page_count, paged_reply};
use crate::db::bingos::{self, Bingo};
use crate::db::teams::{
    self, AssignOutcome, CreateOutcome, DeleteOutcome, RenameOutcome, Team, TeamMember,
};
use crate::state::{Context, Error};

const MAX_NAME_CHARS: usize = 100;
const TEAMS_PER_PAGE: i64 = 5;
const AUTOCOMPLETE_LIMIT: i64 = 25;
const MAX_MEMBER_TEXT_CHARS: usize = 700;

/// Manage the teams of a bingo.
///
/// `list` is open to everyone. The other subcommands need Manage Server or a role named
/// `bingo_admin`, each carrying its own check because the group also holds a public command.
#[poise::command(
    slash_command,
    guild_only,
    subcommands(
        "create",
        "assign",
        "unassign",
        "rename",
        "delete",
        "size",
        "list",
        "group_help"
    ),
    subcommand_required
)]
pub async fn team(_ctx: Context<'_>) -> Result<(), Error> {
    Ok(())
}

/// Trims a team name and collapses runs of spaces, or explains why it cannot be used.
///
/// Errors are written for the person who typed the name.
fn clean_team_name(input: &str) -> Result<String, String> {
    let name = input.split_whitespace().collect::<Vec<_>>().join(" ");
    if name.is_empty() || name.chars().count() > MAX_NAME_CHARS {
        return Err(format!(
            "The team name must be between 1 and {MAX_NAME_CHARS} characters."
        ));
    }
    Ok(name)
}

/// Finds the string value of a command option by name, looking inside subcommands too.
///
/// Autocomplete only receives what the user has typed in one option, but the other options of the
/// same command are in the interaction, which is how team suggestions know the chosen bingo.
pub(crate) fn string_option(options: &[ResolvedOption<'_>], name: &str) -> Option<String> {
    for option in options {
        match &option.value {
            ResolvedValue::String(value) if option.name == name => {
                return Some((*value).to_string());
            }
            ResolvedValue::Autocomplete { value, .. } if option.name == name => {
                return Some((*value).to_string());
            }
            ResolvedValue::SubCommand(inner) | ResolvedValue::SubCommandGroup(inner) => {
                if let Some(found) = string_option(inner, name) {
                    return Some(found);
                }
            }
            _ => {}
        }
    }
    None
}

/// Suggests teams of the bingo already chosen in the same command.
///
/// Gives no suggestions until a bingo that exists on this server has been picked.
pub(crate) async fn autocomplete_team_name(
    ctx: Context<'_>,
    partial: &str,
) -> CreateAutocompleteResponse {
    let empty = CreateAutocompleteResponse::new();
    let poise::Context::Application(app) = ctx else {
        return empty;
    };
    let Some(bingo_name) = string_option(&app.interaction.data.options(), "bingo") else {
        return empty;
    };
    let Ok(guild_id) = guild_id_of(ctx) else {
        return empty;
    };

    let pool = &ctx.data().db;
    let bingo = match bingos::find_by_name(pool, guild_id, &bingo_name).await {
        Ok(Some(bingo)) => bingo,
        Ok(None) => return empty,
        Err(error) => return suggestions("team name", Err(error)),
    };
    suggestions(
        "team name",
        teams::names_matching(pool, bingo.id, partial, AUTOCOMPLETE_LIMIT).await,
    )
}

/// Finds a team of a bingo by name, or tells the user privately that there is none.
pub(crate) async fn find_team_or_reply(
    ctx: Context<'_>,
    bingo: &Bingo,
    name: &str,
) -> Result<Option<Team>, Error> {
    let team = teams::find_by_name(&ctx.data().db, bingo.id, name).await?;
    if team.is_none() {
        reply_private(
            ctx,
            format!("**{}** has no team called **{}**.", bingo.name, name.trim()),
        )
        .await?;
    }
    Ok(team)
}

/// The reply when a team is at the bingo's team size and cannot take another player.
fn full_message(team: &Team, size: i32) -> String {
    format!(
        "**{}** already has {size} active players, which is the team size, so nobody was moved. Take someone off it first, or raise the size with `/team size`.",
        team.name
    )
}

/// The reply to a successful `/team assign`.
///
/// `previous` is the team the player was on before, and `members` the active players the team
/// has now.
fn assigned_message(
    who: &str,
    bingo: &Bingo,
    team: &Team,
    previous: Option<&Team>,
    members: i64,
) -> String {
    match previous {
        Some(old) if old.id == team.id => {
            format!("{who} is already on **{}**.", team.name)
        }
        Some(old) => format!(
            "Moved {who} from **{}** to **{}** in **{}**. The team now has {members} active players.",
            old.name, team.name, bingo.name
        ),
        None => format!(
            "Put {who} on **{}** in **{}**. The team now has {members} active players.",
            team.name, bingo.name
        ),
    }
}

/// The reply to `/team size`.
///
/// `over_size` is how many teams already hold more active players than the new size allows.
fn size_message(bingo: &Bingo, size: Option<i32>, over_size: i64) -> String {
    let mut text = match size {
        Some(size) => format!(
            "Teams in **{}** now hold at most {size} players.",
            bingo.name
        ),
        None => format!("Teams in **{}** no longer have a size limit.", bingo.name),
    };
    if over_size > 0 {
        let verb = if over_size == 1 { "holds" } else { "hold" };
        text.push_str(&format!(
            "\n\n{} already {verb} more than that. They were left as they are, but no more players can be added to them until they shrink.",
            plural(over_size, "team")
        ));
    }
    text
}

/// One line for a team member: a mention, their RuneScape name if linked, and a removed mark.
fn member_line(member: &TeamMember) -> String {
    let mut line = format!("<@{}>", member.discord_id);
    if let Some(name) = &member.runescape_name {
        line.push_str(&format!(" · {name}"));
    }
    if member.removed {
        line.push_str(" · Removed");
    }
    line
}

/// The text of one team in `/team list`: its name and size, then its members.
///
/// A long member list is cut off with a count of how many were left out, so the embed stays
/// within Discord's size limits.
fn team_block(team: &Team, members: &[&TeamMember]) -> String {
    let mut text = format!(
        "**{}** · {}",
        team.name,
        plural(members.len() as i64, "member")
    );

    let mut shown = 0;
    let mut used = 0;
    let mut lines = String::new();
    for member in members {
        let line = member_line(member);
        if used + line.chars().count() + 1 > MAX_MEMBER_TEXT_CHARS {
            break;
        }
        used += line.chars().count() + 1;
        lines.push('\n');
        lines.push_str(&line);
        shown += 1;
    }
    text.push_str(&lines);
    if shown < members.len() {
        text.push_str(&format!("\n…and {} more", members.len() - shown));
    }
    text
}

/// Creates a team in a bingo. Team names are unique within a bingo, ignoring case.
#[poise::command(
    slash_command,
    guild_only,
    check = "crate::commands::access::bingo_admin"
)]
pub async fn create(
    ctx: Context<'_>,
    #[description = "The bingo"]
    #[autocomplete = "autocomplete_bingo_name"]
    bingo: String,
    #[description = "Name of the new team"] name: String,
) -> Result<(), Error> {
    let Some(bingo) = find_bingo_or_reply(ctx, &bingo).await? else {
        return Ok(());
    };
    let name = match clean_team_name(&name) {
        Ok(name) => name,
        Err(message) => return reply_private(ctx, message).await,
    };

    let text = match teams::create(&ctx.data().db, bingo.id, &name).await? {
        CreateOutcome::Created(team) => format!(
            "Created team **{}** in **{}**. Put players on it with `/team assign`.",
            team.name, bingo.name
        ),
        CreateOutcome::NameTaken => {
            format!("**{}** already has a team called **{name}**.", bingo.name)
        }
    };
    reply_private(ctx, text).await
}

/// Puts a player on a team, moving them if they were on another.
///
/// The player must have joined the bingo and must not be removed. A player is on one team at a
/// time. The reply is private.
#[poise::command(
    slash_command,
    guild_only,
    check = "crate::commands::access::bingo_admin"
)]
pub async fn assign(
    ctx: Context<'_>,
    #[description = "The bingo"]
    #[autocomplete = "autocomplete_bingo_name"]
    bingo: String,
    #[description = "The player to put on the team"] player: serenity::User,
    #[description = "The team"]
    #[autocomplete = "autocomplete_team_name"]
    team: String,
) -> Result<(), Error> {
    let Some(bingo) = find_bingo_or_reply(ctx, &bingo).await? else {
        return Ok(());
    };
    let Some(target) = find_team_or_reply(ctx, &bingo, &team).await? else {
        return Ok(());
    };
    let Some(participant) = find_active_participant_or_reply(ctx, &bingo, &player).await? else {
        return Ok(());
    };
    let pool = &ctx.data().db;
    let who = format!("<@{}>", participant.discord_id);

    let current = teams::team_of(pool, participant.id).await?;
    let text = match teams::assign(pool, participant.id, target.id).await? {
        AssignOutcome::TeamFull { size } => full_message(&target, size),
        AssignOutcome::Assigned { members } => {
            assigned_message(&who, &bingo, &target, current.as_ref(), members)
        }
    };
    reply_private(ctx, text).await
}

/// Takes a player off their team. The reply is private.
#[poise::command(
    slash_command,
    guild_only,
    check = "crate::commands::access::bingo_admin"
)]
pub async fn unassign(
    ctx: Context<'_>,
    #[description = "The bingo"]
    #[autocomplete = "autocomplete_bingo_name"]
    bingo: String,
    #[description = "The player to take off their team"] player: serenity::User,
) -> Result<(), Error> {
    let Some(bingo) = find_bingo_or_reply(ctx, &bingo).await? else {
        return Ok(());
    };
    let pool = &ctx.data().db;
    let Some(participant) = find_participant_or_reply(ctx, &bingo, &player).await? else {
        return Ok(());
    };
    let discord_id = participant.discord_id;

    let previous = teams::team_of(pool, participant.id).await?;
    let text = match previous {
        Some(team) if teams::unassign(pool, participant.id).await? => format!(
            "Took <@{discord_id}> off **{}** in **{}**.",
            team.name, bingo.name
        ),
        _ => format!(
            "<@{discord_id}> is not on a team in **{}**. Nothing was changed.",
            bingo.name
        ),
    };
    reply_private(ctx, text).await
}

/// Renames a team. The new name must not clash with another team in the bingo.
#[poise::command(
    slash_command,
    guild_only,
    check = "crate::commands::access::bingo_admin"
)]
pub async fn rename(
    ctx: Context<'_>,
    #[description = "The bingo"]
    #[autocomplete = "autocomplete_bingo_name"]
    bingo: String,
    #[description = "The team to rename"]
    #[autocomplete = "autocomplete_team_name"]
    team: String,
    #[description = "The new name"] new_name: String,
) -> Result<(), Error> {
    let Some(bingo) = find_bingo_or_reply(ctx, &bingo).await? else {
        return Ok(());
    };
    let Some(existing) = find_team_or_reply(ctx, &bingo, &team).await? else {
        return Ok(());
    };
    let new_name = match clean_team_name(&new_name) {
        Ok(name) => name,
        Err(message) => return reply_private(ctx, message).await,
    };

    let text = match teams::rename(&ctx.data().db, existing.id, &new_name).await? {
        RenameOutcome::Renamed => format!(
            "Renamed **{}** to **{new_name}** in **{}**.",
            existing.name, bingo.name
        ),
        RenameOutcome::NameTaken => {
            format!(
                "**{}** already has a team called **{new_name}**.",
                bingo.name
            )
        }
        RenameOutcome::NotFound => format!("**{}** no longer exists.", existing.name),
    };
    reply_private(ctx, text).await
}

/// Deletes a team that has no members.
///
/// A team with members, removed players included, is refused: move them off it with
/// `/team assign` or `/team unassign` first. The reply is private.
#[poise::command(
    slash_command,
    guild_only,
    check = "crate::commands::access::bingo_admin"
)]
pub async fn delete(
    ctx: Context<'_>,
    #[description = "The bingo"]
    #[autocomplete = "autocomplete_bingo_name"]
    bingo: String,
    #[description = "The team to delete"]
    #[autocomplete = "autocomplete_team_name"]
    team: String,
) -> Result<(), Error> {
    let Some(bingo) = find_bingo_or_reply(ctx, &bingo).await? else {
        return Ok(());
    };
    let Some(existing) = find_team_or_reply(ctx, &bingo, &team).await? else {
        return Ok(());
    };

    let text = match teams::delete(&ctx.data().db, existing.id).await? {
        DeleteOutcome::Deleted => {
            format!(
                "Deleted team **{}** from **{}**.",
                existing.name, bingo.name
            )
        }
        DeleteOutcome::HasMembers(count) => format!(
            "**{}** still has {}, so it was not deleted. Move them off the team first.",
            existing.name,
            plural(count, "member")
        ),
        DeleteOutcome::NotFound => format!("**{}** no longer exists.", existing.name),
    };
    reply_private(ctx, text).await
}

/// Sets how many players each team in a bingo can hold. Use 0 for no limit.
///
/// Every team in a bingo shares the same size. Only active players count towards it, so a removed
/// player does not take a place. Teams already larger than the new size are left alone, and the
/// reply says how many there are. The reply is private.
#[poise::command(
    slash_command,
    guild_only,
    check = "crate::commands::access::bingo_admin"
)]
pub async fn size(
    ctx: Context<'_>,
    #[description = "The bingo"]
    #[autocomplete = "autocomplete_bingo_name"]
    bingo: String,
    #[description = "Players per team, or 0 for no limit"]
    #[min = 0]
    size: i32,
) -> Result<(), Error> {
    let Some(bingo) = find_bingo_or_reply(ctx, &bingo).await? else {
        return Ok(());
    };
    let pool = &ctx.data().db;
    let size = (size > 0).then_some(size);

    bingos::set_team_size(pool, bingo.id, size).await?;
    let over_size = teams::count_over_size(pool, bingo.id).await?;
    reply_private(ctx, size_message(&bingo, size, over_size)).await
}

/// Shows a bingo's teams and who is on them. The reply is private.
///
/// Teams are listed alphabetically, five to a page. Removed players are still shown on their
/// team, marked as removed. The footer says how many active players are not on a team.
#[poise::command(slash_command, guild_only)]
pub async fn list(
    ctx: Context<'_>,
    #[description = "The bingo"]
    #[autocomplete = "autocomplete_bingo_name"]
    bingo: String,
) -> Result<(), Error> {
    let Some(bingo) = find_bingo_or_reply(ctx, &bingo).await? else {
        return Ok(());
    };
    let pool = &ctx.data().db;

    if teams::count(pool, bingo.id).await? == 0 {
        return reply_private(ctx, format!("**{}** has no teams yet.", bingo.name)).await;
    }

    let bingo = &bingo;
    paged_reply(ctx, move |page| async move {
        let total = teams::count(pool, bingo.id).await?;
        let total_pages = page_count(total, TEAMS_PER_PAGE);
        let page_teams = teams::list(pool, bingo.id, TEAMS_PER_PAGE, page * TEAMS_PER_PAGE).await?;
        let ids: Vec<i64> = page_teams.iter().map(|team| team.id).collect();
        let members = teams::members_of(pool, &ids).await?;
        let without_team = teams::count_without_team(pool, bingo.id).await?;

        let blocks = page_teams
            .iter()
            .map(|team| {
                let own: Vec<&TeamMember> =
                    members.iter().filter(|m| m.team_id == team.id).collect();
                team_block(team, &own)
            })
            .collect::<Vec<_>>()
            .join("\n\n");
        let embed = CreateEmbed::new()
            .title(format!("Teams: {}", bingo.name))
            .description(blocks)
            .footer(CreateEmbedFooter::new(format!(
                "Page {} of {total_pages} · {total} teams · {without_team} without a team",
                page + 1
            )));
        Ok(PageView { embed, total_pages })
    })
    .await
}

#[cfg(test)]
mod tests {
    use chrono::{DateTime, Utc};

    use super::*;

    fn at(timestamp: &str) -> DateTime<Utc> {
        timestamp.parse().unwrap()
    }

    fn team_named(name: &str) -> Team {
        Team {
            id: 1,
            bingo_id: 1,
            name: name.to_string(),
            created_at: at("2026-12-03T00:00:00Z"),
        }
    }

    fn member(discord_id: i64, name: Option<&str>, removed: bool) -> TeamMember {
        TeamMember {
            team_id: 1,
            discord_id,
            runescape_name: name.map(str::to_string),
            removed,
        }
    }

    #[test]
    fn team_names_are_trimmed_and_inner_spaces_collapsed() {
        assert_eq!(
            clean_team_name("  Red   Dragons "),
            Ok("Red Dragons".to_string())
        );
    }

    #[test]
    fn empty_and_overlong_team_names_are_refused() {
        assert!(clean_team_name("   ").is_err());
        assert!(clean_team_name(&"x".repeat(101)).is_err());
        assert!(clean_team_name(&"x".repeat(100)).is_ok());
    }

    #[test]
    fn a_member_line_shows_mention_name_and_removed_mark() {
        assert_eq!(member_line(&member(42, None, false)), "<@42>");
        assert_eq!(
            member_line(&member(42, Some("Example"), true)),
            "<@42> · Example · Removed"
        );
    }

    #[test]
    fn a_team_block_names_the_team_counts_members_and_lists_them() {
        let one = member(1, Some("Example"), false);
        let two = member(2, None, false);

        let text = team_block(&team_named("Red"), &[&one, &two]);

        assert!(text.starts_with("**Red** · 2 members"));
        assert!(text.contains("<@1> · Example"));
        assert!(text.contains("<@2>"));
    }

    #[test]
    fn an_empty_team_and_a_single_member_team_read_correctly() {
        assert_eq!(team_block(&team_named("Red"), &[]), "**Red** · 0 members");
        let only = member(1, None, false);
        assert!(team_block(&team_named("Red"), &[&only]).starts_with("**Red** · 1 member\n"));
    }

    #[test]
    fn a_very_long_member_list_is_cut_with_a_count_of_the_rest() {
        let members: Vec<TeamMember> = (1..=100)
            .map(|id| member(100_000_000_000_000_000 + id, Some("Example Player"), false))
            .collect();
        let refs: Vec<&TeamMember> = members.iter().collect();

        let text = team_block(&team_named("Red"), &refs);

        assert!(text.chars().count() < 900);
        assert!(text.contains("more"));
        assert!(text.contains("**Red** · 100 members"));
    }

    fn a_bingo() -> Bingo {
        Bingo {
            ..crate::test_support::bingo()
        }
    }

    #[test]
    fn assigning_a_new_player_says_how_full_the_team_is() {
        let text = assigned_message("<@42>", &a_bingo(), &team_named("Red"), None, 3);

        assert!(text.contains("Put <@42> on **Red** in **Winter**"));
        assert!(text.contains("now has 3 active players"));
    }

    #[test]
    fn assigning_to_another_team_says_where_they_came_from() {
        let mut old = team_named("Blue");
        old.id = 2;

        let text = assigned_message("<@42>", &a_bingo(), &team_named("Red"), Some(&old), 2);

        assert!(text.contains("from **Blue** to **Red**"));
    }

    #[test]
    fn assigning_to_the_same_team_changes_nothing() {
        let text = assigned_message(
            "<@42>",
            &a_bingo(),
            &team_named("Red"),
            Some(&team_named("Red")),
            2,
        );

        assert_eq!(text, "<@42> is already on **Red**.");
    }

    #[test]
    fn a_full_team_message_names_the_size_and_the_ways_out() {
        let text = full_message(&team_named("Red"), 4);

        assert!(text.contains("**Red** already has 4 active players"));
        assert!(text.contains("/team size"));
    }

    #[test]
    fn the_size_reply_states_the_limit_or_its_removal() {
        assert_eq!(
            size_message(&a_bingo(), Some(4), 0),
            "Teams in **Winter** now hold at most 4 players."
        );
        assert_eq!(
            size_message(&a_bingo(), None, 0),
            "Teams in **Winter** no longer have a size limit."
        );
    }

    #[test]
    fn the_size_reply_warns_about_teams_already_over_the_new_size() {
        let text = size_message(&a_bingo(), Some(2), 1);

        assert!(text.contains("1 team already holds more than that"));
        let text = size_message(&a_bingo(), Some(2), 3);
        assert!(text.contains("3 teams already hold more than that"));
    }
}
