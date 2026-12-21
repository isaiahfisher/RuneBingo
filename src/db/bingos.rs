use anyhow::{Context, Result};
use chrono::{DateTime, Utc};
use sqlx::PgPool;

use crate::db::contains_pattern;
use crate::db::status::Status;

/// A bingo as stored in the database.
#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct Bingo {
    pub id: i64,
    pub name: String,
    pub guild_id: i64,
    pub starts_at: DateTime<Utc>,
    pub ends_at: DateTime<Utc>,
    pub board_rows: i32,
    pub board_columns: i32,
    pub member_fee: i64,
    pub guest_fee: i64,
    pub team_size: Option<i32>,
}

/// The values needed to create a bingo.
///
/// The database enforces the same rules as the checks in the command layer (trimmed name of
/// 1-100 characters, positive board size, end after start), so a value that skips validation is
/// rejected by Postgres with an error and not stored.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewBingo {
    pub guild_id: i64,
    pub name: String,
    pub starts_at: DateTime<Utc>,
    pub ends_at: DateTime<Utc>,
    pub board_rows: i32,
    pub board_columns: i32,
    pub member_fee: i64,
    pub guest_fee: i64,
    pub team_size: Option<i32>,
}

/// The result of trying to create a bingo.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CreateOutcome {
    Created(Bingo),
    NameTaken,
}

/// Creates a bingo, unless the guild already has one with the same name (ignoring case).
/// Archived bingos do not count, so their names can be used again.
///
/// A name clash is an expected outcome, not an error, so callers can tell the user instead of
/// reporting a failure.
///
/// # Errors
/// Returns an error if the query fails, including when a value breaks a table constraint.
pub async fn create(pool: &PgPool, new: &NewBingo) -> Result<CreateOutcome> {
    let created = sqlx::query_as::<_, Bingo>(
        "INSERT INTO pvm_bingo.bingos
             (name, guild_id, starts_at, ends_at, board_rows, board_columns, member_fee, guest_fee,
              team_size)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9)
         ON CONFLICT (guild_id, (LOWER(name))) WHERE archived_at IS NULL DO NOTHING
         RETURNING id, name, guild_id, starts_at, ends_at, board_rows, board_columns,
                   member_fee, guest_fee, team_size",
    )
    .bind(&new.name)
    .bind(new.guild_id)
    .bind(new.starts_at)
    .bind(new.ends_at)
    .bind(new.board_rows)
    .bind(new.board_columns)
    .bind(new.member_fee)
    .bind(new.guest_fee)
    .bind(new.team_size)
    .fetch_optional(pool)
    .await
    .with_context(|| format!("failed to create bingo {:?}", new.name))?;

    Ok(match created {
        Some(bingo) => CreateOutcome::Created(bingo),
        None => CreateOutcome::NameTaken,
    })
}

impl Bingo {
    /// The bingo's status at `now`. It runs from `starts_at` up to but not including `ends_at`,
    /// matching the exclusive end date used when a bingo is created.
    pub fn status_at(&self, now: DateTime<Utc>) -> Status {
        if now < self.starts_at {
            Status::Upcoming
        } else if now < self.ends_at {
            Status::Running
        } else {
            Status::Ended
        }
    }
}

/// How much has been set up for a bingo, shown by `/bingo info`.
///
/// Participants who have been removed are left out of the counts and of `expected_fees`, except
/// that `paid_players` and `collected_fees` still include removed participants who are marked
/// paid. `donations` adds up every donation to the bingo, which is kept apart from the fees.
/// `expected_fees` adds up each active participant's entry fee, which is the member fee for clan
/// members and the guest fee for everyone else. `collected_fees` adds up everyone marked paid,
/// removed participants included, because their money has been received until an admin clears
/// the mark.
#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct BingoStats {
    pub participants: i64,
    pub linked_players: i64,
    pub teams: i64,
    pub tiles: i64,
    pub paid_players: i64,
    pub expected_fees: i64,
    pub collected_fees: i64,
    pub donations: i64,
}

impl Bingo {
    /// The entry fee a participant owes: the member fee for clan members, else the guest fee.
    pub fn fee_for(&self, is_clan_member: bool) -> i64 {
        if is_clan_member {
            self.member_fee
        } else {
            self.guest_fee
        }
    }
}

/// Which of a guild's bingos to list: the current ones, optionally of one status, or the
/// archived ones.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Listing {
    Current(Option<Status>),
    Archived,
}

impl Listing {
    /// The status rank to filter by, or `None` for every status.
    fn rank(self) -> Option<i32> {
        match self {
            Listing::Current(status) => status.map(Status::rank),
            Listing::Archived => None,
        }
    }

    /// Whether the listing holds archived bingos.
    fn archived(self) -> bool {
        self == Listing::Archived
    }
}

/// Returns one page of a guild's bingos, running first, then upcoming (soonest first), then
/// ended (most recent first). `listing` picks the current bingos, optionally of one status, or
/// the archived ones, which have all ended and so come most recent first.
///
/// `now` decides which bingos count as running, upcoming or ended, and is a parameter so the
/// result is repeatable. Use [`count_for_guild`] with the same arguments for the page count.
///
/// # Errors
/// Returns an error if the query fails.
pub async fn list_for_guild(
    pool: &PgPool,
    guild_id: i64,
    listing: Listing,
    now: DateTime<Utc>,
    limit: i64,
    offset: i64,
) -> Result<Vec<Bingo>> {
    sqlx::query_as::<_, Bingo>(
        "WITH ranked AS (
             SELECT id, name, guild_id, starts_at, ends_at, board_rows, board_columns,
                    member_fee, guest_fee, team_size,
                    CASE WHEN $2 < starts_at THEN 1 WHEN $2 < ends_at THEN 0 ELSE 2 END AS rank
             FROM pvm_bingo.bingos
             WHERE guild_id = $1 AND (archived_at IS NOT NULL) = $6
         )
         SELECT id, name, guild_id, starts_at, ends_at, board_rows, board_columns,
                member_fee, guest_fee, team_size
         FROM ranked
         WHERE ($3::int IS NULL OR rank = $3)
         ORDER BY rank,
                  CASE WHEN rank = 1 THEN starts_at END ASC,
                  CASE WHEN rank = 2 THEN ends_at END DESC,
                  starts_at, id
         LIMIT $4 OFFSET $5",
    )
    .bind(guild_id)
    .bind(now)
    .bind(listing.rank())
    .bind(limit)
    .bind(offset)
    .bind(listing.archived())
    .fetch_all(pool)
    .await
    .with_context(|| format!("failed to list the bingos of guild {guild_id}"))
}

/// Counts the guild's bingos in a listing, with statuses taken at `now`.
///
/// # Errors
/// Returns an error if the query fails.
pub async fn count_for_guild(
    pool: &PgPool,
    guild_id: i64,
    listing: Listing,
    now: DateTime<Utc>,
) -> Result<i64> {
    sqlx::query_scalar(
        "SELECT COUNT(*) FROM pvm_bingo.bingos
         WHERE guild_id = $1
           AND (archived_at IS NOT NULL) = $4
           AND ($3::int IS NULL
                OR $3 = CASE WHEN $2 < starts_at THEN 1 WHEN $2 < ends_at THEN 0 ELSE 2 END)",
    )
    .bind(guild_id)
    .bind(now)
    .bind(listing.rank())
    .bind(listing.archived())
    .fetch_one(pool)
    .await
    .with_context(|| format!("failed to count the bingos of guild {guild_id}"))
}

/// Finds a guild's bingo by name, ignoring case and surrounding space. Archived bingos are not
/// found, since their names may have been used again.
///
/// # Errors
/// Returns an error if the query fails.
pub async fn find_by_name(pool: &PgPool, guild_id: i64, name: &str) -> Result<Option<Bingo>> {
    sqlx::query_as::<_, Bingo>(
        "SELECT id, name, guild_id, starts_at, ends_at, board_rows, board_columns,
                member_fee, guest_fee, team_size
         FROM pvm_bingo.bingos
         WHERE guild_id = $1 AND LOWER(name) = LOWER($2) AND archived_at IS NULL",
    )
    .bind(guild_id)
    .bind(name.trim())
    .fetch_optional(pool)
    .await
    .with_context(|| format!("failed to look up bingo {name:?} in guild {guild_id}"))
}

/// Finds a bingo by its id.
///
/// # Errors
/// Returns an error if the query fails.
pub async fn find_by_id(pool: &PgPool, bingo_id: i64) -> Result<Option<Bingo>> {
    sqlx::query_as::<_, Bingo>(
        "SELECT id, name, guild_id, starts_at, ends_at, board_rows, board_columns,
                member_fee, guest_fee, team_size
         FROM pvm_bingo.bingos
         WHERE id = $1",
    )
    .bind(bingo_id)
    .fetch_optional(pool)
    .await
    .with_context(|| format!("failed to look up bingo {bingo_id}"))
}

/// Sets how many active players each team of a bingo may hold, or removes the limit with `None`.
///
/// Teams already larger than the new size are left as they are; the limit only stops more players
/// being added.
///
/// # Errors
/// Returns an error if the bingo does not exist, the size is below 1, or the query fails.
pub async fn set_team_size(pool: &PgPool, bingo_id: i64, team_size: Option<i32>) -> Result<()> {
    let done = sqlx::query("UPDATE pvm_bingo.bingos SET team_size = $2 WHERE id = $1")
        .bind(bingo_id)
        .bind(team_size)
        .execute(pool)
        .await
        .with_context(|| format!("failed to set the team size of bingo {bingo_id}"))?;
    anyhow::ensure!(done.rows_affected() == 1, "bingo {bingo_id} does not exist");
    Ok(())
}

/// Changes a bingo's board size, deleting the tiles that fall outside it, in one transaction.
///
/// `expected_removed` holds the ids of the tiles the admin agreed to lose. When the tiles outside
/// the new size are not exactly those, because someone changed the board in the meantime,
/// nothing changes and `false` is returned. A deleted tile takes its claims with it. The caller
/// checks that the board may still change.
///
/// # Errors
/// Returns an error if the bingo does not exist, a size is below 1, or a query fails.
pub async fn resize(
    pool: &PgPool,
    bingo_id: i64,
    rows: i32,
    columns: i32,
    expected_removed: &[i64],
) -> Result<bool> {
    let context = || format!("failed to resize the board of bingo {bingo_id}");
    let mut transaction = pool.begin().await.with_context(context)?;
    let mut removed: Vec<i64> = sqlx::query_scalar(
        "DELETE FROM pvm_bingo.tiles WHERE bingo_id = $1 AND (row >= $2 OR col >= $3)
         RETURNING id",
    )
    .bind(bingo_id)
    .bind(rows)
    .bind(columns)
    .fetch_all(&mut *transaction)
    .await
    .with_context(context)?;
    let mut expected = expected_removed.to_vec();
    removed.sort_unstable();
    expected.sort_unstable();
    if removed != expected {
        transaction.rollback().await.with_context(context)?;
        return Ok(false);
    }
    let done = sqlx::query(
        "UPDATE pvm_bingo.bingos SET board_rows = $2, board_columns = $3 WHERE id = $1",
    )
    .bind(bingo_id)
    .bind(rows)
    .bind(columns)
    .execute(&mut *transaction)
    .await
    .with_context(context)?;
    anyhow::ensure!(done.rows_affected() == 1, "bingo {bingo_id} does not exist");
    transaction.commit().await.with_context(context)?;
    Ok(true)
}

/// Sets a new end time for a bingo that has not been archived, if it is later than the current
/// one. Returns whether it changed.
///
/// # Errors
/// Returns an error if the query fails.
pub async fn extend(pool: &PgPool, bingo_id: i64, ends_at: DateTime<Utc>) -> Result<bool> {
    let done = sqlx::query(
        "UPDATE pvm_bingo.bingos SET ends_at = $2
         WHERE id = $1 AND ends_at < $2 AND archived_at IS NULL",
    )
    .bind(bingo_id)
    .bind(ends_at)
    .execute(pool)
    .await
    .with_context(|| format!("failed to extend bingo {bingo_id}"))?;
    Ok(done.rows_affected() == 1)
}

/// Archives a bingo, recording who did it and when, unless it is already archived. Returns
/// whether it was archived now.
///
/// Everything attached to the bingo is kept. It only stops being found by name.
///
/// # Errors
/// Returns an error if the query fails.
pub async fn archive(
    pool: &PgPool,
    bingo_id: i64,
    archived_by: i64,
    archived_at: DateTime<Utc>,
) -> Result<bool> {
    let done = sqlx::query(
        "UPDATE pvm_bingo.bingos SET archived_at = $3, archived_by = $2
         WHERE id = $1 AND archived_at IS NULL",
    )
    .bind(bingo_id)
    .bind(archived_by)
    .bind(archived_at)
    .execute(pool)
    .await
    .with_context(|| format!("failed to archive bingo {bingo_id}"))?;
    Ok(done.rows_affected() == 1)
}

/// Returns up to `limit` names of a guild's current bingos that contain `search`, for
/// autocomplete. Archived bingos are left out.
///
/// # Errors
/// Returns an error if the query fails.
pub async fn names_matching(
    pool: &PgPool,
    guild_id: i64,
    search: &str,
    limit: i64,
) -> Result<Vec<String>> {
    sqlx::query_scalar(
        "SELECT name FROM pvm_bingo.bingos
         WHERE guild_id = $1 AND name ILIKE $2 AND archived_at IS NULL
         ORDER BY LOWER(name), id
         LIMIT $3",
    )
    .bind(guild_id)
    .bind(contains_pattern(search))
    .bind(limit)
    .fetch_all(pool)
    .await
    .with_context(|| format!("failed to search bingo names in guild {guild_id}"))
}

/// Counts what has been set up for a bingo: participants, how many of them have a RuneScape
/// name linked, teams and placed tiles.
///
/// # Errors
/// Returns an error if the query fails.
pub async fn stats(pool: &PgPool, bingo_id: i64) -> Result<BingoStats> {
    sqlx::query_as::<_, BingoStats>(
        "SELECT
             (SELECT COUNT(*) FROM pvm_bingo.bingo_participants
               WHERE bingo_id = $1 AND removed_at IS NULL) AS participants,
             (SELECT COUNT(runescape_name) FROM pvm_bingo.bingo_participants
               WHERE bingo_id = $1 AND removed_at IS NULL) AS linked_players,
             (SELECT COUNT(*) FROM pvm_bingo.teams WHERE bingo_id = $1) AS teams,
             (SELECT COUNT(*) FROM pvm_bingo.tiles WHERE bingo_id = $1) AS tiles,
             (SELECT COUNT(*) FROM pvm_bingo.bingo_participants
               WHERE bingo_id = $1 AND paid_at IS NOT NULL) AS paid_players,
             (SELECT COALESCE(SUM(CASE WHEN p.is_clan_member THEN b.member_fee ELSE b.guest_fee END), 0)::bigint
                FROM pvm_bingo.bingo_participants p
                JOIN pvm_bingo.bingos b ON b.id = p.bingo_id
               WHERE p.bingo_id = $1 AND p.removed_at IS NULL) AS expected_fees,
             (SELECT COALESCE(SUM(CASE WHEN p.is_clan_member THEN b.member_fee ELSE b.guest_fee END), 0)::bigint
                FROM pvm_bingo.bingo_participants p
                JOIN pvm_bingo.bingos b ON b.id = p.bingo_id
               WHERE p.bingo_id = $1 AND p.paid_at IS NOT NULL) AS collected_fees,
             (SELECT COALESCE(SUM(amount), 0)::bigint
                FROM pvm_bingo.donations WHERE bingo_id = $1) AS donations",
    )
    .bind(bingo_id)
    .fetch_one(pool)
    .await
    .with_context(|| format!("failed to count the contents of bingo {bingo_id}"))
}

/// The period during which a participant's drops count.
///
/// It starts at the later of the bingo's start time and the moment the participant signed up
/// or was last restored, and ends at the bingo's end time, or when the participant was removed if that came first. Both ends are inclusive: a drop at exactly `starts_at` or
/// exactly `ends_at` counts. If someone signs up after the bingo has ended, `starts_at` is
/// after `ends_at` and nothing is contained.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CountingWindow {
    pub starts_at: DateTime<Utc>,
    pub ends_at: DateTime<Utc>,
}

impl CountingWindow {
    /// Works out a participant's window from their bingo's dates and their own.
    ///
    /// The start is the later of the bingo's start and the moment the participant signed up, or
    /// was last restored after a removal (`rejoined_at`), so a drop from before then does not count
    /// even if the bingo was already running. The end is the earlier of the bingo's end and the
    /// moment the participant was removed, so nothing after a removal counts while drops from
    /// before it are unaffected.
    pub fn for_participant(
        bingo_starts_at: DateTime<Utc>,
        bingo_ends_at: DateTime<Utc>,
        signed_up_at: DateTime<Utc>,
        rejoined_at: Option<DateTime<Utc>>,
        removed_at: Option<DateTime<Utc>>,
    ) -> Self {
        Self {
            starts_at: bingo_starts_at.max(rejoined_at.unwrap_or(signed_up_at)),
            ends_at: removed_at.map_or(bingo_ends_at, |removed| removed.min(bingo_ends_at)),
        }
    }

    /// Whether a moment falls inside the window, boundaries included.
    pub fn contains(&self, moment: DateTime<Utc>) -> bool {
        moment >= self.starts_at && moment <= self.ends_at
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(timestamp: &str) -> DateTime<Utc> {
        timestamp.parse().unwrap()
    }

    fn window() -> CountingWindow {
        CountingWindow {
            starts_at: at("2026-12-01T00:00:00Z"),
            ends_at: at("2026-12-08T00:00:00Z"),
        }
    }

    fn new_bingo(guild_id: i64, name: &str) -> NewBingo {
        NewBingo {
            guild_id,
            name: name.to_string(),
            starts_at: at("2026-12-03T00:00:00Z"),
            ends_at: at("2027-01-03T00:00:00Z"),
            board_rows: 3,
            board_columns: 5,
            member_fee: 2_000_000,
            guest_fee: 5_000_000,
            team_size: None,
        }
    }

    #[sqlx::test]
    async fn create_returns_the_stored_bingo(pool: PgPool) {
        let outcome = create(&pool, &new_bingo(10, "Winter Bingo")).await.unwrap();

        let CreateOutcome::Created(bingo) = outcome else {
            panic!("expected the bingo to be created");
        };
        assert_eq!(bingo.name, "Winter Bingo");
        assert_eq!(bingo.guild_id, 10);
        assert_eq!(bingo.starts_at, at("2026-12-03T00:00:00Z"));
        assert_eq!(bingo.ends_at, at("2027-01-03T00:00:00Z"));
        assert_eq!((bingo.board_rows, bingo.board_columns), (3, 5));
        assert_eq!((bingo.member_fee, bingo.guest_fee), (2_000_000, 5_000_000));
    }

    #[sqlx::test]
    async fn a_name_clash_in_the_same_guild_is_reported_not_created(pool: PgPool) {
        create(&pool, &new_bingo(10, "Winter Bingo")).await.unwrap();

        let outcome = create(&pool, &new_bingo(10, "winter bingo")).await.unwrap();

        assert_eq!(outcome, CreateOutcome::NameTaken);
        let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM pvm_bingo.bingos")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(count, 1);
    }

    #[sqlx::test]
    async fn the_same_name_is_allowed_in_another_guild(pool: PgPool) {
        create(&pool, &new_bingo(10, "Winter Bingo")).await.unwrap();

        let outcome = create(&pool, &new_bingo(11, "Winter Bingo")).await.unwrap();

        assert!(matches!(outcome, CreateOutcome::Created(_)));
    }

    #[sqlx::test]
    async fn a_value_that_breaks_a_constraint_is_an_error(pool: PgPool) {
        let mut bingo = new_bingo(10, "Backwards");
        bingo.ends_at = bingo.starts_at;

        assert!(create(&pool, &bingo).await.is_err());
    }

    async fn tile_at(pool: &PgPool, bingo_id: i64, item_id: i64, row: i32, column: i32) -> i64 {
        sqlx::query_scalar(
            "INSERT INTO pvm_bingo.tiles (bingo_id, row, col, item_id, count_mode, required_count)
             VALUES ($1, $2, $3, $4, 'total', 1) RETURNING id",
        )
        .bind(bingo_id)
        .bind(row)
        .bind(column)
        .bind(item_id)
        .fetch_one(pool)
        .await
        .unwrap()
    }

    #[sqlx::test]
    async fn resizing_deletes_the_agreed_tiles_outside_or_changes_nothing(pool: PgPool) {
        let CreateOutcome::Created(bingo) = create(&pool, &new_bingo(10, "Shrink")).await.unwrap()
        else {
            panic!("expected the bingo to be created");
        };
        let item: i64 = sqlx::query_scalar(
            "INSERT INTO pvm_bingo.items (name) VALUES ('Example item') RETURNING id",
        )
        .fetch_one(&pool)
        .await
        .unwrap();
        let kept = tile_at(&pool, bingo.id, item, 0, 0).await;
        let low = tile_at(&pool, bingo.id, item, 2, 1).await;
        let wide = tile_at(&pool, bingo.id, item, 0, 4).await;
        let tile_ids = || async {
            let ids: Vec<i64> = sqlx::query_scalar(
                "SELECT id FROM pvm_bingo.tiles WHERE bingo_id = $1 ORDER BY id",
            )
            .bind(bingo.id)
            .fetch_all(&pool)
            .await
            .unwrap();
            ids
        };

        assert!(!resize(&pool, bingo.id, 2, 4, &[low]).await.unwrap());
        assert_eq!(tile_ids().await, [kept, low, wide]);
        let unchanged = find_by_name(&pool, 10, "Shrink").await.unwrap().unwrap();
        assert_eq!((unchanged.board_rows, unchanged.board_columns), (3, 5));

        assert!(resize(&pool, bingo.id, 2, 4, &[wide, low]).await.unwrap());
        assert_eq!(tile_ids().await, [kept]);
        let resized = find_by_name(&pool, 10, "Shrink").await.unwrap().unwrap();
        assert_eq!((resized.board_rows, resized.board_columns), (2, 4));
    }

    fn now() -> DateTime<Utc> {
        at("2026-12-10T12:00:00Z")
    }

    async fn bingo_between(
        pool: &PgPool,
        guild_id: i64,
        name: &str,
        from: &str,
        to: &str,
    ) -> Bingo {
        let mut new = new_bingo(guild_id, name);
        new.starts_at = at(from);
        new.ends_at = at(to);
        match create(pool, &new).await.unwrap() {
            CreateOutcome::Created(bingo) => bingo,
            CreateOutcome::NameTaken => panic!("expected {name:?} to be created"),
        }
    }

    async fn seed_guild_bingos(pool: &PgPool) {
        bingo_between(
            pool,
            10,
            "Ended old",
            "2026-11-01T00:00:00Z",
            "2026-11-08T00:00:00Z",
        )
        .await;
        bingo_between(
            pool,
            10,
            "Upcoming far",
            "2027-01-05T00:00:00Z",
            "2027-01-12T00:00:00Z",
        )
        .await;
        bingo_between(
            pool,
            10,
            "Running",
            "2026-12-08T00:00:00Z",
            "2026-12-15T00:00:00Z",
        )
        .await;
        bingo_between(
            pool,
            10,
            "Ended recent",
            "2026-12-01T00:00:00Z",
            "2026-12-08T00:00:00Z",
        )
        .await;
        bingo_between(
            pool,
            10,
            "Upcoming near",
            "2026-12-20T00:00:00Z",
            "2026-12-27T00:00:00Z",
        )
        .await;
        bingo_between(
            pool,
            11,
            "Other guild",
            "2026-12-08T00:00:00Z",
            "2026-12-15T00:00:00Z",
        )
        .await;
    }

    fn names(bingos: &[Bingo]) -> Vec<&str> {
        bingos.iter().map(|bingo| bingo.name.as_str()).collect()
    }

    #[test]
    fn status_changes_exactly_at_the_start_and_the_end() {
        let bingo = crate::test_support::bingo();

        assert_eq!(
            bingo.status_at(at("2026-12-02T23:59:59Z")),
            Status::Upcoming
        );
        assert_eq!(bingo.status_at(at("2026-12-03T00:00:00Z")), Status::Running);
        assert_eq!(bingo.status_at(at("2027-01-02T23:59:59Z")), Status::Running);
        assert_eq!(bingo.status_at(at("2027-01-03T00:00:00Z")), Status::Ended);
    }

    #[sqlx::test]
    async fn list_puts_running_first_then_upcoming_soonest_then_ended_newest(pool: PgPool) {
        seed_guild_bingos(&pool).await;

        let listed = list_for_guild(&pool, 10, Listing::Current(None), now(), 25, 0)
            .await
            .unwrap();

        assert_eq!(
            names(&listed),
            [
                "Running",
                "Upcoming near",
                "Upcoming far",
                "Ended recent",
                "Ended old"
            ]
        );
    }

    #[sqlx::test]
    async fn list_only_includes_the_requested_guild(pool: PgPool) {
        seed_guild_bingos(&pool).await;

        let other = list_for_guild(&pool, 11, Listing::Current(None), now(), 25, 0)
            .await
            .unwrap();

        assert_eq!(names(&other), ["Other guild"]);
        assert!(
            list_for_guild(&pool, 99, Listing::Current(None), now(), 25, 0)
                .await
                .unwrap()
                .is_empty()
        );
        assert_eq!(
            count_for_guild(&pool, 99, Listing::Current(None), now())
                .await
                .unwrap(),
            0
        );
    }

    #[sqlx::test]
    async fn list_and_count_can_filter_by_status(pool: PgPool) {
        seed_guild_bingos(&pool).await;

        for (status, expected) in [
            (Status::Running, vec!["Running"]),
            (Status::Upcoming, vec!["Upcoming near", "Upcoming far"]),
            (Status::Ended, vec!["Ended recent", "Ended old"]),
        ] {
            let listed = list_for_guild(&pool, 10, Listing::Current(Some(status)), now(), 25, 0)
                .await
                .unwrap();
            assert_eq!(names(&listed), expected);
            let counted = count_for_guild(&pool, 10, Listing::Current(Some(status)), now())
                .await
                .unwrap();
            assert_eq!(counted, expected.len() as i64);
        }
        assert_eq!(
            count_for_guild(&pool, 10, Listing::Current(None), now())
                .await
                .unwrap(),
            5
        );
    }

    #[sqlx::test]
    async fn list_pages_keep_the_order(pool: PgPool) {
        seed_guild_bingos(&pool).await;

        let first = list_for_guild(&pool, 10, Listing::Current(None), now(), 2, 0)
            .await
            .unwrap();
        let second = list_for_guild(&pool, 10, Listing::Current(None), now(), 2, 2)
            .await
            .unwrap();
        let third = list_for_guild(&pool, 10, Listing::Current(None), now(), 2, 4)
            .await
            .unwrap();

        assert_eq!(names(&first), ["Running", "Upcoming near"]);
        assert_eq!(names(&second), ["Upcoming far", "Ended recent"]);
        assert_eq!(names(&third), ["Ended old"]);
    }

    #[sqlx::test]
    async fn a_bingo_ending_exactly_now_is_ended_and_one_starting_now_is_running(pool: PgPool) {
        bingo_between(
            &pool,
            10,
            "Just ended",
            "2026-12-03T00:00:00Z",
            "2026-12-10T12:00:00Z",
        )
        .await;
        bingo_between(
            &pool,
            10,
            "Just started",
            "2026-12-10T12:00:00Z",
            "2026-12-17T00:00:00Z",
        )
        .await;

        let running = list_for_guild(
            &pool,
            10,
            Listing::Current(Some(Status::Running)),
            now(),
            25,
            0,
        )
        .await
        .unwrap();
        let ended = list_for_guild(
            &pool,
            10,
            Listing::Current(Some(Status::Ended)),
            now(),
            25,
            0,
        )
        .await
        .unwrap();

        assert_eq!(names(&running), ["Just started"]);
        assert_eq!(names(&ended), ["Just ended"]);
    }

    #[sqlx::test]
    async fn find_by_name_ignores_case_and_is_scoped_to_the_guild(pool: PgPool) {
        let created = bingo_between(
            &pool,
            10,
            "Winter Bingo",
            "2026-12-03T00:00:00Z",
            "2027-01-03T00:00:00Z",
        )
        .await;

        let found = find_by_name(&pool, 10, "  winter BINGO ").await.unwrap();

        assert_eq!(found, Some(created));
        assert!(
            find_by_name(&pool, 11, "Winter Bingo")
                .await
                .unwrap()
                .is_none()
        );
        assert!(find_by_name(&pool, 10, "Nope").await.unwrap().is_none());
    }

    #[sqlx::test]
    async fn names_matching_searches_only_this_guild(pool: PgPool) {
        seed_guild_bingos(&pool).await;

        let upcoming = names_matching(&pool, 10, "UP", 25).await.unwrap();
        let everything = names_matching(&pool, 10, "", 3).await.unwrap();

        assert_eq!(upcoming, ["Upcoming far", "Upcoming near"]);
        assert_eq!(everything.len(), 3);
        assert!(
            names_matching(&pool, 11, "running", 25)
                .await
                .unwrap()
                .is_empty()
        );
    }

    #[sqlx::test]
    async fn stats_of_an_empty_bingo_are_all_zero(pool: PgPool) {
        let bingo = bingo_between(
            &pool,
            10,
            "Empty",
            "2026-12-03T00:00:00Z",
            "2027-01-03T00:00:00Z",
        )
        .await;

        let counted = stats(&pool, bingo.id).await.unwrap();

        assert_eq!(
            counted,
            BingoStats {
                participants: 0,
                linked_players: 0,
                teams: 0,
                tiles: 0,
                paid_players: 0,
                expected_fees: 0,
                collected_fees: 0,
                donations: 0,
            }
        );
    }

    #[sqlx::test]
    async fn stats_count_participants_links_teams_and_tiles_for_that_bingo_only(pool: PgPool) {
        let bingo = bingo_between(
            &pool,
            10,
            "Busy",
            "2026-12-03T00:00:00Z",
            "2027-01-03T00:00:00Z",
        )
        .await;
        let other = bingo_between(
            &pool,
            10,
            "Other",
            "2026-12-03T00:00:00Z",
            "2027-01-03T00:00:00Z",
        )
        .await;

        for (discord_id, bingo_id, name) in [
            (1, bingo.id, Some("Example")),
            (2, bingo.id, None),
            (1, other.id, Some("Example")),
        ] {
            sqlx::query(
                "INSERT INTO pvm_bingo.bingo_participants (discord_id, bingo_id, runescape_name)
                 VALUES ($1, $2, $3)",
            )
            .bind(discord_id)
            .bind(bingo_id)
            .bind(name)
            .execute(&pool)
            .await
            .unwrap();
        }
        sqlx::query("INSERT INTO pvm_bingo.teams (bingo_id, name) VALUES ($1, 'Red'), ($1, 'Blue'), ($2, 'Red')")
            .bind(bingo.id)
            .bind(other.id)
            .execute(&pool)
            .await
            .unwrap();
        let item_id: i64 = sqlx::query_scalar(
            "INSERT INTO pvm_bingo.items (name) VALUES ('Example item') RETURNING id",
        )
        .fetch_one(&pool)
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO pvm_bingo.tiles (bingo_id, row, col, item_id, count_mode, required_count)
             VALUES ($1, 0, 0, $3, 'total', 1), ($1, 0, 1, $3, 'total', 1), ($2, 0, 0, $3, 'total', 1)",
        )
        .bind(bingo.id)
        .bind(other.id)
        .bind(item_id)
        .execute(&pool)
        .await
        .unwrap();

        let counted = stats(&pool, bingo.id).await.unwrap();

        assert_eq!(
            counted,
            BingoStats {
                participants: 2,
                linked_players: 1,
                teams: 2,
                tiles: 2,
                paid_players: 0,
                expected_fees: 10_000_000,
                collected_fees: 0,
                donations: 0,
            }
        );
    }

    #[sqlx::test]
    async fn stats_total_the_fees_by_member_or_guest_and_by_paid_status(pool: PgPool) {
        let mut new = new_bingo(10, "Fees");
        new.member_fee = 2_000_000;
        new.guest_fee = 5_000_000;
        let CreateOutcome::Created(bingo) = create(&pool, &new).await.unwrap() else {
            panic!("expected the bingo to be created");
        };

        for (discord_id, is_member, paid) in [
            (1, true, true),
            (2, false, true),
            (3, false, false),
            (4, true, false),
        ] {
            sqlx::query(
                "INSERT INTO pvm_bingo.bingo_participants
                     (discord_id, bingo_id, is_clan_member, paid_at, paid_by)
                 VALUES ($1, $2, $3,
                         CASE WHEN $4 THEN NOW() END,
                         CASE WHEN $4 THEN 99 END)",
            )
            .bind(discord_id)
            .bind(bingo.id)
            .bind(is_member)
            .bind(paid)
            .execute(&pool)
            .await
            .unwrap();
        }

        let counted = stats(&pool, bingo.id).await.unwrap();

        assert_eq!(counted.participants, 4);
        assert_eq!(counted.paid_players, 2);
        assert_eq!(counted.expected_fees, 2 * 2_000_000 + 2 * 5_000_000);
        assert_eq!(counted.collected_fees, 2_000_000 + 5_000_000);
    }

    #[test]
    fn the_fee_depends_on_clan_membership() {
        let mut bingo = Bingo {
            member_fee: 2_000_000,
            guest_fee: 5_000_000,
            ..crate::test_support::bingo()
        };

        assert_eq!(bingo.fee_for(true), 2_000_000);
        assert_eq!(bingo.fee_for(false), 5_000_000);

        bingo.member_fee = 0;
        assert_eq!(bingo.fee_for(true), 0);
    }

    #[test]
    fn a_moment_inside_the_window_is_contained() {
        assert!(window().contains(at("2026-12-04T12:00:00Z")));
    }

    #[test]
    fn both_boundaries_are_inclusive() {
        assert!(window().contains(at("2026-12-01T00:00:00Z")));
        assert!(window().contains(at("2026-12-08T00:00:00Z")));
    }

    #[test]
    fn a_moment_one_second_outside_is_not_contained() {
        assert!(!window().contains(at("2026-11-30T23:59:59Z")));
        assert!(!window().contains(at("2026-12-08T00:00:01Z")));
    }

    fn window_for(
        signed_up: &str,
        rejoined: Option<&str>,
        removed: Option<&str>,
    ) -> CountingWindow {
        CountingWindow::for_participant(
            at("2026-12-01T00:00:00Z"),
            at("2026-12-08T00:00:00Z"),
            at(signed_up),
            rejoined.map(at),
            removed.map(at),
        )
    }

    #[test]
    fn signing_up_before_the_bingo_starts_uses_the_bingos_start() {
        assert_eq!(window_for("2026-11-20T09:00:00Z", None, None), window());
    }

    #[test]
    fn signing_up_during_the_bingo_starts_the_window_at_signup() {
        let found = window_for("2026-12-04T12:30:00Z", None, None);

        assert_eq!(found.starts_at, at("2026-12-04T12:30:00Z"));
        assert_eq!(found.ends_at, at("2026-12-08T00:00:00Z"));
    }

    #[test]
    fn signing_up_after_the_bingo_ends_leaves_nothing_to_count() {
        let found = window_for("2026-12-09T00:00:00Z", None, None);

        assert!(!found.contains(at("2026-12-05T00:00:00Z")));
        assert!(!found.contains(at("2026-12-09T00:00:00Z")));
        assert!(!found.contains(at("2026-12-10T00:00:00Z")));
    }

    #[test]
    fn a_removal_ends_the_counting_window_early() {
        let found = window_for("2026-12-02T00:00:00Z", None, Some("2026-12-05T00:00:00Z"));

        assert_eq!(found.starts_at, at("2026-12-02T00:00:00Z"));
        assert_eq!(found.ends_at, at("2026-12-05T00:00:00Z"));
    }

    #[test]
    fn a_removal_after_the_bingo_ends_does_not_extend_the_window() {
        let found = window_for("2026-12-02T00:00:00Z", None, Some("2027-02-01T00:00:00Z"));

        assert_eq!(found.ends_at, at("2026-12-08T00:00:00Z"));
    }

    #[test]
    fn a_restore_restarts_the_window_and_skips_the_gap() {
        let found = window_for("2026-11-20T00:00:00Z", Some("2026-12-06T00:00:00Z"), None);

        assert!(!found.contains(at("2026-12-03T00:00:00Z")));
        assert!(!found.contains(at("2026-12-05T00:00:00Z")));
        assert!(found.contains(at("2026-12-07T00:00:00Z")));
    }

    #[sqlx::test]
    async fn stats_leave_removed_participants_out_of_the_counts_but_keep_their_payments(
        pool: PgPool,
    ) {
        let mut new = new_bingo(10, "Removal");
        new.member_fee = 2_000_000;
        new.guest_fee = 5_000_000;
        let CreateOutcome::Created(bingo) = create(&pool, &new).await.unwrap() else {
            panic!("expected the bingo to be created");
        };

        for (discord_id, name, paid, removed) in [
            (1, Some("Example"), true, false),
            (2, Some("Test Player"), true, true),
            (3, None, false, true),
        ] {
            sqlx::query(
                "INSERT INTO pvm_bingo.bingo_participants
                     (discord_id, bingo_id, runescape_name, paid_at, paid_by, removed_at, removed_by)
                 VALUES ($1, $2, $3,
                         CASE WHEN $4 THEN NOW() END, CASE WHEN $4 THEN 99 END,
                         CASE WHEN $5 THEN NOW() END, CASE WHEN $5 THEN 99 END)",
            )
            .bind(discord_id)
            .bind(bingo.id)
            .bind(name)
            .bind(paid)
            .bind(removed)
            .execute(&pool)
            .await
            .unwrap();
        }

        let counted = stats(&pool, bingo.id).await.unwrap();

        assert_eq!(counted.participants, 1);
        assert_eq!(counted.linked_players, 1);
        assert_eq!(counted.paid_players, 2);
        assert_eq!(counted.expected_fees, 5_000_000);
        assert_eq!(counted.collected_fees, 10_000_000);
    }

    #[sqlx::test]
    async fn stats_add_up_donations_for_that_bingo_only(pool: PgPool) {
        let CreateOutcome::Created(winter) = create(&pool, &new_bingo(10, "Winter")).await.unwrap()
        else {
            panic!("expected the bingo to be created");
        };
        let CreateOutcome::Created(summer) = create(&pool, &new_bingo(10, "Summer")).await.unwrap()
        else {
            panic!("expected the bingo to be created");
        };
        crate::db::donations::add(&pool, winter.id, Some(42), 3_000_000, 99)
            .await
            .unwrap();
        crate::db::donations::add(&pool, winter.id, None, 1_000_000, 99)
            .await
            .unwrap();
        crate::db::donations::add(&pool, summer.id, None, 9_000_000, 99)
            .await
            .unwrap();

        let counted = stats(&pool, winter.id).await.unwrap();

        assert_eq!(counted.donations, 4_000_000);
        assert_eq!(counted.collected_fees, 0);
    }

    #[sqlx::test]
    async fn the_team_size_can_be_set_and_removed(pool: PgPool) {
        let bingo = bingo_between(
            &pool,
            10,
            "Sized",
            "2026-12-03T00:00:00Z",
            "2027-01-03T00:00:00Z",
        )
        .await;
        let team_size = |bingo: &Bingo| {
            let pool = pool.clone();
            let name = bingo.name.clone();
            async move {
                find_by_name(&pool, 10, &name)
                    .await
                    .unwrap()
                    .unwrap()
                    .team_size
            }
        };
        assert_eq!(team_size(&bingo).await, None);

        set_team_size(&pool, bingo.id, Some(4)).await.unwrap();
        assert_eq!(team_size(&bingo).await, Some(4));

        set_team_size(&pool, bingo.id, None).await.unwrap();
        assert_eq!(team_size(&bingo).await, None);
    }

    #[sqlx::test]
    async fn a_team_size_below_one_or_for_a_missing_bingo_is_an_error(pool: PgPool) {
        let bingo = bingo_between(
            &pool,
            10,
            "Sized",
            "2026-12-03T00:00:00Z",
            "2027-01-03T00:00:00Z",
        )
        .await;

        assert!(set_team_size(&pool, bingo.id, Some(0)).await.is_err());
        assert!(set_team_size(&pool, 999, Some(3)).await.is_err());
    }

    #[sqlx::test]
    async fn a_bingo_can_be_created_with_a_team_size(pool: PgPool) {
        let mut new = new_bingo(10, "Sized");
        new.team_size = Some(4);

        let CreateOutcome::Created(bingo) = create(&pool, &new).await.unwrap() else {
            panic!("expected the bingo to be created");
        };

        assert_eq!(bingo.team_size, Some(4));
    }

    #[sqlx::test]
    async fn an_archived_bingo_leaves_lookups_and_lists_and_frees_its_name(pool: PgPool) {
        let old = bingo_between(
            &pool,
            10,
            "Winter",
            "2026-11-01T00:00:00Z",
            "2026-11-08T00:00:00Z",
        )
        .await;

        assert!(archive(&pool, old.id, 99, now()).await.unwrap());
        assert!(!archive(&pool, old.id, 99, now()).await.unwrap());

        assert!(find_by_name(&pool, 10, "Winter").await.unwrap().is_none());
        assert!(names_matching(&pool, 10, "", 25).await.unwrap().is_empty());
        assert_eq!(
            count_for_guild(&pool, 10, Listing::Current(None), now())
                .await
                .unwrap(),
            0
        );
        let archived = list_for_guild(&pool, 10, Listing::Archived, now(), 25, 0)
            .await
            .unwrap();
        assert_eq!(names(&archived), ["Winter"]);
        assert_eq!(
            count_for_guild(&pool, 10, Listing::Archived, now())
                .await
                .unwrap(),
            1
        );

        let again = create(&pool, &new_bingo(10, "winter")).await.unwrap();
        assert!(matches!(again, CreateOutcome::Created(_)));
        assert_eq!(find_by_id(&pool, old.id).await.unwrap(), Some(old));
    }

    #[sqlx::test]
    async fn extend_only_moves_the_end_later_and_never_for_an_archived_bingo(pool: PgPool) {
        let bingo = bingo_between(
            &pool,
            10,
            "Winter",
            "2026-12-03T00:00:00Z",
            "2027-01-03T00:00:00Z",
        )
        .await;

        assert!(
            !extend(&pool, bingo.id, at("2027-01-03T00:00:00Z"))
                .await
                .unwrap()
        );
        assert!(
            !extend(&pool, bingo.id, at("2027-01-01T00:00:00Z"))
                .await
                .unwrap()
        );
        assert!(
            extend(&pool, bingo.id, at("2027-01-10T00:00:00Z"))
                .await
                .unwrap()
        );
        let moved = find_by_id(&pool, bingo.id).await.unwrap().unwrap();
        assert_eq!(moved.ends_at, at("2027-01-10T00:00:00Z"));

        archive(&pool, bingo.id, 99, now()).await.unwrap();
        assert!(
            !extend(&pool, bingo.id, at("2027-02-01T00:00:00Z"))
                .await
                .unwrap()
        );
    }
}
