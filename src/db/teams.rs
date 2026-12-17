use anyhow::{Context, Result};
use chrono::{DateTime, Utc};
use sqlx::PgPool;

use crate::db::contains_pattern;

/// A team within one bingo. Team names are unique per bingo, ignoring case.
#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct Team {
    pub id: i64,
    pub bingo_id: i64,
    pub name: String,
    pub created_at: DateTime<Utc>,
}

/// A participant as shown inside a team.
#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct TeamMember {
    pub team_id: i64,
    pub discord_id: i64,
    pub runescape_name: Option<String>,
    pub removed: bool,
}

/// The result of creating a team.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CreateOutcome {
    Created(Team),
    NameTaken,
}

/// The result of putting a participant on a team.
///
/// `members` is how many active players the team has afterwards.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AssignOutcome {
    Assigned { members: i64 },
    TeamFull { size: i32 },
}

/// The result of renaming a team.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RenameOutcome {
    Renamed,
    NameTaken,
    NotFound,
}

/// The result of deleting a team. A team with members is never deleted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DeleteOutcome {
    Deleted,
    HasMembers(i64),
    NotFound,
}

/// Creates a team in a bingo.
///
/// A name already used by another team in the same bingo, ignoring case, is reported as
/// [`CreateOutcome::NameTaken`]. The caller is expected to pass a cleaned name.
///
/// # Errors
/// Returns an error if the bingo does not exist or the query fails.
pub async fn create(pool: &PgPool, bingo_id: i64, name: &str) -> Result<CreateOutcome> {
    let result = sqlx::query_as::<_, Team>(
        "INSERT INTO pvm_bingo.teams (bingo_id, name) VALUES ($1, $2)
         RETURNING id, bingo_id, name, created_at",
    )
    .bind(bingo_id)
    .bind(name)
    .fetch_one(pool)
    .await;

    match result {
        Ok(team) => Ok(CreateOutcome::Created(team)),
        Err(sqlx::Error::Database(error)) if error.is_unique_violation() => {
            Ok(CreateOutcome::NameTaken)
        }
        Err(error) => Err(error)
            .with_context(|| format!("failed to create team {name:?} in bingo {bingo_id}")),
    }
}

/// Finds a team of a bingo by name, ignoring case.
///
/// # Errors
/// Returns an error if the query fails.
pub async fn find_by_name(pool: &PgPool, bingo_id: i64, name: &str) -> Result<Option<Team>> {
    sqlx::query_as::<_, Team>(
        "SELECT id, bingo_id, name, created_at FROM pvm_bingo.teams
         WHERE bingo_id = $1 AND LOWER(name) = LOWER($2)",
    )
    .bind(bingo_id)
    .bind(name.trim())
    .fetch_optional(pool)
    .await
    .with_context(|| format!("failed to look up team {name:?} in bingo {bingo_id}"))
}

/// Names of a bingo's teams that contain `search`, alphabetically, for autocomplete.
///
/// # Errors
/// Returns an error if the query fails.
pub async fn names_matching(
    pool: &PgPool,
    bingo_id: i64,
    search: &str,
    limit: i64,
) -> Result<Vec<String>> {
    sqlx::query_scalar(
        "SELECT name FROM pvm_bingo.teams
         WHERE bingo_id = $1 AND name ILIKE $2
         ORDER BY LOWER(name), id LIMIT $3",
    )
    .bind(bingo_id)
    .bind(contains_pattern(search))
    .bind(limit)
    .fetch_all(pool)
    .await
    .with_context(|| format!("failed to search team names in bingo {bingo_id}"))
}

/// How many teams a bingo has.
///
/// # Errors
/// Returns an error if the query fails.
pub async fn count(pool: &PgPool, bingo_id: i64) -> Result<i64> {
    sqlx::query_scalar("SELECT COUNT(*) FROM pvm_bingo.teams WHERE bingo_id = $1")
        .bind(bingo_id)
        .fetch_one(pool)
        .await
        .with_context(|| format!("failed to count the teams of bingo {bingo_id}"))
}

/// One page of a bingo's teams, alphabetically.
///
/// # Errors
/// Returns an error if the query fails.
pub async fn list(pool: &PgPool, bingo_id: i64, limit: i64, offset: i64) -> Result<Vec<Team>> {
    sqlx::query_as::<_, Team>(
        "SELECT id, bingo_id, name, created_at FROM pvm_bingo.teams
         WHERE bingo_id = $1 ORDER BY LOWER(name), id LIMIT $2 OFFSET $3",
    )
    .bind(bingo_id)
    .bind(limit)
    .bind(offset)
    .fetch_all(pool)
    .await
    .with_context(|| format!("failed to list the teams of bingo {bingo_id}"))
}

/// Everyone on the given teams, including removed participants, in the order they joined.
///
/// # Errors
/// Returns an error if the query fails.
pub async fn members_of(pool: &PgPool, team_ids: &[i64]) -> Result<Vec<TeamMember>> {
    sqlx::query_as::<_, TeamMember>(
        "SELECT team_id, discord_id, runescape_name, removed_at IS NOT NULL AS removed
         FROM pvm_bingo.bingo_participants
         WHERE team_id = ANY($1)
         ORDER BY created_at, id",
    )
    .bind(team_ids)
    .fetch_all(pool)
    .await
    .context("failed to list team members")
}

/// How many active participants of a bingo are not on any team.
///
/// # Errors
/// Returns an error if the query fails.
pub async fn count_without_team(pool: &PgPool, bingo_id: i64) -> Result<i64> {
    sqlx::query_scalar(
        "SELECT COUNT(*) FROM pvm_bingo.bingo_participants
         WHERE bingo_id = $1 AND team_id IS NULL AND removed_at IS NULL",
    )
    .bind(bingo_id)
    .fetch_one(pool)
    .await
    .with_context(|| format!("failed to count players without a team in bingo {bingo_id}"))
}

/// The team a participant is on, if any.
///
/// # Errors
/// Returns an error if the query fails.
pub async fn team_of(pool: &PgPool, participant_id: i64) -> Result<Option<Team>> {
    sqlx::query_as::<_, Team>(
        "SELECT t.id, t.bingo_id, t.name, t.created_at
         FROM pvm_bingo.teams t
         JOIN pvm_bingo.bingo_participants p ON p.team_id = t.id
         WHERE p.id = $1",
    )
    .bind(participant_id)
    .fetch_optional(pool)
    .await
    .with_context(|| format!("failed to look up the team of participant {participant_id}"))
}

/// Puts a participant on a team, moving them if they were on another.
///
/// When the bingo has a team size and the team already holds that many active players, nothing
/// changes and [`AssignOutcome::TeamFull`] is returned. The check and the move happen together
/// with the team row locked, so two admins cannot overfill a team at once. The database refuses a
/// team from a different bingo than the participant's.
///
/// # Errors
/// Returns an error if the participant or team does not exist, they belong to different bingos,
/// or a query fails.
pub async fn assign(pool: &PgPool, participant_id: i64, team_id: i64) -> Result<AssignOutcome> {
    let mut transaction = pool
        .begin()
        .await
        .context("failed to start a transaction")?;

    let row: Option<(Option<i32>, i64)> = sqlx::query_as(
        "SELECT b.team_size,
                (SELECT COUNT(*) FROM pvm_bingo.bingo_participants p
                  WHERE p.team_id = t.id AND p.removed_at IS NULL AND p.id <> $2)
         FROM pvm_bingo.teams t
         JOIN pvm_bingo.bingos b ON b.id = t.bingo_id
         WHERE t.id = $1
         FOR UPDATE OF t",
    )
    .bind(team_id)
    .bind(participant_id)
    .fetch_optional(&mut *transaction)
    .await
    .with_context(|| format!("failed to look up team {team_id}"))?;
    let (team_size, others) = row.with_context(|| format!("team {team_id} does not exist"))?;

    if let Some(size) = team_size
        && others >= i64::from(size)
    {
        return Ok(AssignOutcome::TeamFull { size });
    }

    let done = sqlx::query("UPDATE pvm_bingo.bingo_participants SET team_id = $2 WHERE id = $1")
        .bind(participant_id)
        .bind(team_id)
        .execute(&mut *transaction)
        .await
        .with_context(|| format!("failed to put participant {participant_id} on team {team_id}"))?;
    anyhow::ensure!(
        done.rows_affected() == 1,
        "participant {participant_id} does not exist"
    );

    transaction
        .commit()
        .await
        .context("failed to commit the team assignment")?;
    Ok(AssignOutcome::Assigned {
        members: others + 1,
    })
}

/// How many teams of a bingo hold more active players than the bingo's team size allows.
///
/// This happens when the size is lowered after players were assigned. Always zero when the bingo
/// has no team size.
///
/// # Errors
/// Returns an error if the query fails.
pub async fn count_over_size(pool: &PgPool, bingo_id: i64) -> Result<i64> {
    sqlx::query_scalar(
        "SELECT COUNT(*) FROM (
             SELECT t.id
             FROM pvm_bingo.teams t
             JOIN pvm_bingo.bingos b ON b.id = t.bingo_id
             JOIN pvm_bingo.bingo_participants p ON p.team_id = t.id AND p.removed_at IS NULL
             WHERE t.bingo_id = $1 AND b.team_size IS NOT NULL
             GROUP BY t.id, b.team_size
             HAVING COUNT(*) > b.team_size) over_size",
    )
    .bind(bingo_id)
    .fetch_one(pool)
    .await
    .with_context(|| format!("failed to count the oversized teams of bingo {bingo_id}"))
}

/// Takes a participant off their team. Returns `false` if they were not on one.
///
/// # Errors
/// Returns an error if the query fails.
pub async fn unassign(pool: &PgPool, participant_id: i64) -> Result<bool> {
    let done = sqlx::query(
        "UPDATE pvm_bingo.bingo_participants SET team_id = NULL
         WHERE id = $1 AND team_id IS NOT NULL",
    )
    .bind(participant_id)
    .execute(pool)
    .await
    .with_context(|| format!("failed to take participant {participant_id} off their team"))?;
    Ok(done.rows_affected() == 1)
}

/// Renames a team.
///
/// # Errors
/// Returns an error if the query fails.
pub async fn rename(pool: &PgPool, team_id: i64, new_name: &str) -> Result<RenameOutcome> {
    let result = sqlx::query("UPDATE pvm_bingo.teams SET name = $2 WHERE id = $1")
        .bind(team_id)
        .bind(new_name)
        .execute(pool)
        .await;

    match result {
        Ok(done) if done.rows_affected() == 1 => Ok(RenameOutcome::Renamed),
        Ok(_) => Ok(RenameOutcome::NotFound),
        Err(sqlx::Error::Database(error)) if error.is_unique_violation() => {
            Ok(RenameOutcome::NameTaken)
        }
        Err(error) => Err(error).with_context(|| format!("failed to rename team {team_id}")),
    }
}

/// Deletes a team that has no members, counting removed participants as members.
///
/// # Errors
/// Returns an error if a query fails.
pub async fn delete(pool: &PgPool, team_id: i64) -> Result<DeleteOutcome> {
    let mut transaction = pool
        .begin()
        .await
        .context("failed to start a transaction")?;

    let exists: Option<i64> =
        sqlx::query_scalar("SELECT id FROM pvm_bingo.teams WHERE id = $1 FOR UPDATE")
            .bind(team_id)
            .fetch_optional(&mut *transaction)
            .await
            .with_context(|| format!("failed to look up team {team_id}"))?;
    if exists.is_none() {
        return Ok(DeleteOutcome::NotFound);
    }

    let members: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM pvm_bingo.bingo_participants WHERE team_id = $1")
            .bind(team_id)
            .fetch_one(&mut *transaction)
            .await
            .with_context(|| format!("failed to count the members of team {team_id}"))?;
    if members > 0 {
        return Ok(DeleteOutcome::HasMembers(members));
    }

    sqlx::query("DELETE FROM pvm_bingo.teams WHERE id = $1")
        .bind(team_id)
        .execute(&mut *transaction)
        .await
        .with_context(|| format!("failed to delete team {team_id}"))?;
    transaction
        .commit()
        .await
        .context("failed to commit the team deletion")?;
    Ok(DeleteOutcome::Deleted)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::participants::{self, JoinOutcome};

    async fn bingo(pool: &PgPool, name: &str) -> i64 {
        sqlx::query_scalar(
            "INSERT INTO pvm_bingo.bingos (name, guild_id, starts_at, ends_at, board_rows, board_columns)
             VALUES ($1, 1, '2026-12-01T00:00:00Z', '2027-01-08T00:00:00Z', 3, 3) RETURNING id",
        )
        .bind(name)
        .fetch_one(pool)
        .await
        .unwrap()
    }

    async fn player(pool: &PgPool, bingo_id: i64, discord_id: i64) -> i64 {
        let JoinOutcome::Joined(participant) =
            participants::join(pool, bingo_id, discord_id, false)
                .await
                .unwrap()
        else {
            panic!("expected a fresh join");
        };
        participant.id
    }

    async fn team(pool: &PgPool, bingo_id: i64, name: &str) -> Team {
        match create(pool, bingo_id, name).await.unwrap() {
            CreateOutcome::Created(team) => team,
            CreateOutcome::NameTaken => panic!("expected the team to be created"),
        }
    }

    #[sqlx::test]
    async fn a_created_team_can_be_found_ignoring_case(pool: PgPool) {
        let bingo_id = bingo(&pool, "Winter").await;
        let created = team(&pool, bingo_id, "Red Dragons").await;

        let found = find_by_name(&pool, bingo_id, "  red DRAGONS ")
            .await
            .unwrap();

        assert_eq!(found, Some(created));
    }

    #[sqlx::test]
    async fn a_name_clash_in_one_bingo_is_reported_but_other_bingos_may_reuse_it(pool: PgPool) {
        let winter = bingo(&pool, "Winter").await;
        let summer = bingo(&pool, "Summer").await;
        team(&pool, winter, "Red Dragons").await;

        assert_eq!(
            create(&pool, winter, "red dragons").await.unwrap(),
            CreateOutcome::NameTaken
        );
        assert!(matches!(
            create(&pool, summer, "Red Dragons").await.unwrap(),
            CreateOutcome::Created(_)
        ));
    }

    #[sqlx::test]
    async fn a_team_in_a_missing_bingo_is_an_error(pool: PgPool) {
        assert!(create(&pool, 999, "Ghosts").await.is_err());
    }

    #[sqlx::test]
    async fn assigning_moves_a_player_between_teams(pool: PgPool) {
        let bingo_id = bingo(&pool, "Winter").await;
        let red = team(&pool, bingo_id, "Red").await;
        let blue = team(&pool, bingo_id, "Blue").await;
        let id = player(&pool, bingo_id, 1).await;

        assign(&pool, id, red.id).await.unwrap();
        assert_eq!(team_of(&pool, id).await.unwrap(), Some(red));
        assign(&pool, id, blue.id).await.unwrap();

        assert_eq!(team_of(&pool, id).await.unwrap(), Some(blue));
    }

    #[sqlx::test]
    async fn a_team_from_another_bingo_is_refused(pool: PgPool) {
        let winter = bingo(&pool, "Winter").await;
        let summer = bingo(&pool, "Summer").await;
        let foreign = team(&pool, summer, "Red").await;
        let id = player(&pool, winter, 1).await;

        assert!(assign(&pool, id, foreign.id).await.is_err());
        assert_eq!(team_of(&pool, id).await.unwrap(), None);
    }

    #[sqlx::test]
    async fn unassigning_reports_whether_anything_changed(pool: PgPool) {
        let bingo_id = bingo(&pool, "Winter").await;
        let red = team(&pool, bingo_id, "Red").await;
        let id = player(&pool, bingo_id, 1).await;
        assign(&pool, id, red.id).await.unwrap();

        assert!(unassign(&pool, id).await.unwrap());
        assert!(!unassign(&pool, id).await.unwrap());
        assert_eq!(team_of(&pool, id).await.unwrap(), None);
    }

    #[sqlx::test]
    async fn members_are_listed_per_team_with_removed_ones_marked(pool: PgPool) {
        let bingo_id = bingo(&pool, "Winter").await;
        let red = team(&pool, bingo_id, "Red").await;
        let blue = team(&pool, bingo_id, "Blue").await;
        let first = player(&pool, bingo_id, 1).await;
        let second = player(&pool, bingo_id, 2).await;
        let third = player(&pool, bingo_id, 3).await;
        participants::linking::link_name(&pool, first, "Example")
            .await
            .unwrap();
        assign(&pool, first, red.id).await.unwrap();
        assign(&pool, second, red.id).await.unwrap();
        assign(&pool, third, blue.id).await.unwrap();
        participants::removal::remove(&pool, second, 99, false)
            .await
            .unwrap();

        let members = members_of(&pool, &[red.id]).await.unwrap();

        assert_eq!(members.len(), 2);
        assert_eq!(members[0].discord_id, 1);
        assert_eq!(members[0].runescape_name.as_deref(), Some("Example"));
        assert!(!members[0].removed);
        assert!(members[1].removed);
    }

    #[sqlx::test]
    async fn players_without_a_team_are_counted_and_removed_ones_are_not(pool: PgPool) {
        let bingo_id = bingo(&pool, "Winter").await;
        let red = team(&pool, bingo_id, "Red").await;
        let first = player(&pool, bingo_id, 1).await;
        player(&pool, bingo_id, 2).await;
        let third = player(&pool, bingo_id, 3).await;
        assign(&pool, first, red.id).await.unwrap();
        participants::removal::remove(&pool, third, 99, false)
            .await
            .unwrap();
        player(&pool, bingo_id, 4).await;

        assert_eq!(count_without_team(&pool, bingo_id).await.unwrap(), 2);
    }

    #[sqlx::test]
    async fn teams_list_alphabetically_and_page(pool: PgPool) {
        let bingo_id = bingo(&pool, "Winter").await;
        for name in ["gamma", "Alpha", "beta"] {
            team(&pool, bingo_id, name).await;
        }

        let names = |teams: Vec<Team>| teams.into_iter().map(|t| t.name).collect::<Vec<_>>();
        assert_eq!(count(&pool, bingo_id).await.unwrap(), 3);
        assert_eq!(
            names(list(&pool, bingo_id, 2, 0).await.unwrap()),
            ["Alpha", "beta"]
        );
        assert_eq!(names(list(&pool, bingo_id, 2, 2).await.unwrap()), ["gamma"]);
    }

    #[sqlx::test]
    async fn names_matching_searches_only_this_bingo(pool: PgPool) {
        let winter = bingo(&pool, "Winter").await;
        let summer = bingo(&pool, "Summer").await;
        team(&pool, winter, "Red Dragons").await;
        team(&pool, winter, "Blue Wolves").await;
        team(&pool, summer, "Red Foxes").await;

        let found = names_matching(&pool, winter, "red", 25).await.unwrap();

        assert_eq!(found, ["Red Dragons"]);
    }

    #[sqlx::test]
    async fn renaming_reports_a_clash_and_a_missing_team(pool: PgPool) {
        let bingo_id = bingo(&pool, "Winter").await;
        let red = team(&pool, bingo_id, "Red").await;
        team(&pool, bingo_id, "Blue").await;

        assert_eq!(
            rename(&pool, red.id, "Crimson").await.unwrap(),
            RenameOutcome::Renamed
        );
        assert_eq!(
            rename(&pool, red.id, "blue").await.unwrap(),
            RenameOutcome::NameTaken
        );
        assert_eq!(
            rename(&pool, 999, "Anything").await.unwrap(),
            RenameOutcome::NotFound
        );
        assert_eq!(
            rename(&pool, red.id, "CRIMSON").await.unwrap(),
            RenameOutcome::Renamed
        );
    }

    #[sqlx::test]
    async fn a_team_with_members_is_not_deleted_but_an_empty_one_is(pool: PgPool) {
        let bingo_id = bingo(&pool, "Winter").await;
        let red = team(&pool, bingo_id, "Red").await;
        let id = player(&pool, bingo_id, 1).await;
        assign(&pool, id, red.id).await.unwrap();

        assert_eq!(
            delete(&pool, red.id).await.unwrap(),
            DeleteOutcome::HasMembers(1)
        );
        unassign(&pool, id).await.unwrap();

        assert_eq!(delete(&pool, red.id).await.unwrap(), DeleteOutcome::Deleted);
        assert_eq!(
            delete(&pool, red.id).await.unwrap(),
            DeleteOutcome::NotFound
        );
    }

    #[sqlx::test]
    async fn a_removed_participant_still_blocks_deleting_their_team(pool: PgPool) {
        let bingo_id = bingo(&pool, "Winter").await;
        let red = team(&pool, bingo_id, "Red").await;
        let id = player(&pool, bingo_id, 1).await;
        assign(&pool, id, red.id).await.unwrap();
        participants::removal::remove(&pool, id, 99, false)
            .await
            .unwrap();

        assert_eq!(
            delete(&pool, red.id).await.unwrap(),
            DeleteOutcome::HasMembers(1)
        );
    }

    #[sqlx::test]
    async fn assigning_reports_how_many_active_players_the_team_has(pool: PgPool) {
        let bingo_id = bingo(&pool, "Winter").await;
        let red = team(&pool, bingo_id, "Red").await;
        let first = player(&pool, bingo_id, 1).await;
        let second = player(&pool, bingo_id, 2).await;

        assert_eq!(
            assign(&pool, first, red.id).await.unwrap(),
            AssignOutcome::Assigned { members: 1 }
        );
        assert_eq!(
            assign(&pool, second, red.id).await.unwrap(),
            AssignOutcome::Assigned { members: 2 }
        );
        assert_eq!(
            assign(&pool, second, red.id).await.unwrap(),
            AssignOutcome::Assigned { members: 2 }
        );
    }

    #[sqlx::test]
    async fn a_full_team_refuses_more_players_but_removed_ones_do_not_take_a_place(pool: PgPool) {
        let bingo_id = bingo(&pool, "Winter").await;
        sqlx::query("UPDATE pvm_bingo.bingos SET team_size = 2 WHERE id = $1")
            .bind(bingo_id)
            .execute(&pool)
            .await
            .unwrap();
        let red = team(&pool, bingo_id, "Red").await;
        let first = player(&pool, bingo_id, 1).await;
        let second = player(&pool, bingo_id, 2).await;
        let third = player(&pool, bingo_id, 3).await;
        assign(&pool, first, red.id).await.unwrap();
        assign(&pool, second, red.id).await.unwrap();

        assert_eq!(
            assign(&pool, third, red.id).await.unwrap(),
            AssignOutcome::TeamFull { size: 2 }
        );
        assert_eq!(team_of(&pool, third).await.unwrap(), None);

        participants::removal::remove(&pool, second, 99, false)
            .await
            .unwrap();
        assert_eq!(
            assign(&pool, third, red.id).await.unwrap(),
            AssignOutcome::Assigned { members: 2 }
        );
    }

    #[sqlx::test]
    async fn a_player_already_on_a_full_team_can_be_assigned_to_it_again(pool: PgPool) {
        let bingo_id = bingo(&pool, "Winter").await;
        sqlx::query("UPDATE pvm_bingo.bingos SET team_size = 1 WHERE id = $1")
            .bind(bingo_id)
            .execute(&pool)
            .await
            .unwrap();
        let red = team(&pool, bingo_id, "Red").await;
        let first = player(&pool, bingo_id, 1).await;
        assign(&pool, first, red.id).await.unwrap();

        assert_eq!(
            assign(&pool, first, red.id).await.unwrap(),
            AssignOutcome::Assigned { members: 1 }
        );
    }

    #[sqlx::test]
    async fn teams_over_a_lowered_size_are_counted(pool: PgPool) {
        let bingo_id = bingo(&pool, "Winter").await;
        let red = team(&pool, bingo_id, "Red").await;
        let blue = team(&pool, bingo_id, "Blue").await;
        for (discord_id, team_id) in [(1, red.id), (2, red.id), (3, red.id), (4, blue.id)] {
            let id = player(&pool, bingo_id, discord_id).await;
            assign(&pool, id, team_id).await.unwrap();
        }
        assert_eq!(count_over_size(&pool, bingo_id).await.unwrap(), 0);

        sqlx::query("UPDATE pvm_bingo.bingos SET team_size = 2 WHERE id = $1")
            .bind(bingo_id)
            .execute(&pool)
            .await
            .unwrap();

        assert_eq!(count_over_size(&pool, bingo_id).await.unwrap(), 1);
    }
}
