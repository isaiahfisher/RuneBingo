use anyhow::{Context, Result};
use chrono::{DateTime, Utc};
use sqlx::PgPool;

/// A participant's request to change the RuneScape name linked to their sign-up, waiting for an
/// admin to decide.
///
/// `previous_name` is the name linked when the request was made.
#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct PendingRelink {
    pub id: i64,
    pub participant_id: i64,
    pub discord_id: i64,
    pub previous_name: Option<String>,
    pub requested_name: String,
    pub requested_at: DateTime<Utc>,
}

/// The result of approving a request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ApproveOutcome {
    Approved,
    NameTaken,
    NotPending,
}

/// Files a request to change a participant's linked name to `requested_name`.
///
/// A participant has at most one open request: asking again replaces the name and the time of the
/// earlier one. The caller is expected to pass a name already cleaned and checked.
///
/// # Errors
/// Returns an error if the participant does not exist or the query fails.
pub async fn request(
    pool: &PgPool,
    participant_id: i64,
    requested_name: &str,
    previous_name: Option<&str>,
) -> Result<()> {
    sqlx::query(
        "INSERT INTO pvm_bingo.relink_requests (participant_id, requested_name, previous_name)
         VALUES ($1, $2, $3)
         ON CONFLICT (participant_id) WHERE status = 'pending'
         DO UPDATE SET requested_name = EXCLUDED.requested_name,
                       previous_name = EXCLUDED.previous_name,
                       requested_at = NOW()",
    )
    .bind(participant_id)
    .bind(requested_name)
    .bind(previous_name)
    .execute(pool)
    .await
    .map(|_| ())
    .with_context(|| format!("failed to file a relink request for participant {participant_id}"))
}

/// A user's open request in a bingo, if they have one.
///
/// # Errors
/// Returns an error if the query fails.
pub async fn find_pending(
    pool: &PgPool,
    bingo_id: i64,
    discord_id: i64,
) -> Result<Option<PendingRelink>> {
    sqlx::query_as::<_, PendingRelink>(
        "SELECT r.id, r.participant_id, p.discord_id, r.previous_name, r.requested_name,
                r.requested_at
         FROM pvm_bingo.relink_requests r
         JOIN pvm_bingo.bingo_participants p ON p.id = r.participant_id
         WHERE r.status = 'pending' AND p.bingo_id = $1 AND p.discord_id = $2",
    )
    .bind(bingo_id)
    .bind(discord_id)
    .fetch_optional(pool)
    .await
    .with_context(|| format!("failed to look up the relink request of user {discord_id}"))
}

/// How many requests of active participants in a bingo are waiting for a decision.
///
/// # Errors
/// Returns an error if the query fails.
pub async fn count_pending(pool: &PgPool, bingo_id: i64) -> Result<i64> {
    sqlx::query_scalar(
        "SELECT COUNT(*)
         FROM pvm_bingo.relink_requests r
         JOIN pvm_bingo.bingo_participants p ON p.id = r.participant_id
         WHERE r.status = 'pending' AND p.bingo_id = $1 AND p.removed_at IS NULL",
    )
    .bind(bingo_id)
    .fetch_one(pool)
    .await
    .with_context(|| format!("failed to count the relink requests of bingo {bingo_id}"))
}

/// One page of the requests waiting in a bingo, oldest first.
///
/// Requests from removed participants are left out.
///
/// # Errors
/// Returns an error if the query fails.
pub async fn list_pending(
    pool: &PgPool,
    bingo_id: i64,
    limit: i64,
    offset: i64,
) -> Result<Vec<PendingRelink>> {
    sqlx::query_as::<_, PendingRelink>(
        "SELECT r.id, r.participant_id, p.discord_id, r.previous_name, r.requested_name,
                r.requested_at
         FROM pvm_bingo.relink_requests r
         JOIN pvm_bingo.bingo_participants p ON p.id = r.participant_id
         WHERE r.status = 'pending' AND p.bingo_id = $1 AND p.removed_at IS NULL
         ORDER BY r.requested_at, r.id
         LIMIT $2 OFFSET $3",
    )
    .bind(bingo_id)
    .bind(limit)
    .bind(offset)
    .fetch_all(pool)
    .await
    .with_context(|| format!("failed to list the relink requests of bingo {bingo_id}"))
}

/// Approves a request: the participant's linked name becomes the requested one.
///
/// Both changes happen together or not at all. If someone else in the bingo has linked the name
/// in the meantime, nothing changes and the request stays open so an admin can deny it. The
/// caller is expected to have checked the name with the RuneScape API.
///
/// # Errors
/// Returns an error if a query fails.
pub async fn approve(pool: &PgPool, request_id: i64, admin_id: i64) -> Result<ApproveOutcome> {
    let mut transaction = pool
        .begin()
        .await
        .context("failed to start a transaction")?;

    let open: Option<(i64, String)> = sqlx::query_as(
        "SELECT participant_id, requested_name FROM pvm_bingo.relink_requests
         WHERE id = $1 AND status = 'pending' FOR UPDATE",
    )
    .bind(request_id)
    .fetch_optional(&mut *transaction)
    .await
    .with_context(|| format!("failed to look up relink request {request_id}"))?;
    let Some((participant_id, name)) = open else {
        return Ok(ApproveOutcome::NotPending);
    };

    let linked =
        sqlx::query("UPDATE pvm_bingo.bingo_participants SET runescape_name = $2 WHERE id = $1")
            .bind(participant_id)
            .bind(&name)
            .execute(&mut *transaction)
            .await;
    match linked {
        Ok(_) => {}
        Err(sqlx::Error::Database(error)) if error.is_unique_violation() => {
            return Ok(ApproveOutcome::NameTaken);
        }
        Err(error) => {
            return Err(error).with_context(|| {
                format!("failed to link {name:?} to participant {participant_id}")
            });
        }
    }

    sqlx::query(
        "UPDATE pvm_bingo.relink_requests
         SET status = 'approved', decided_by = $2, decided_at = NOW() WHERE id = $1",
    )
    .bind(request_id)
    .bind(admin_id)
    .execute(&mut *transaction)
    .await
    .with_context(|| format!("failed to close relink request {request_id}"))?;

    transaction
        .commit()
        .await
        .context("failed to commit the approval")?;
    Ok(ApproveOutcome::Approved)
}

/// Denies an open request and leaves the participant's linked name as it is.
///
/// Returns `false` when the request is not open any more.
///
/// # Errors
/// Returns an error if the query fails.
pub async fn deny(pool: &PgPool, request_id: i64, admin_id: i64) -> Result<bool> {
    let done = sqlx::query(
        "UPDATE pvm_bingo.relink_requests
         SET status = 'denied', decided_by = $2, decided_at = NOW()
         WHERE id = $1 AND status = 'pending'",
    )
    .bind(request_id)
    .bind(admin_id)
    .execute(pool)
    .await
    .with_context(|| format!("failed to deny relink request {request_id}"))?;
    Ok(done.rows_affected() == 1)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::participants::{self, JoinOutcome};

    async fn bingo(pool: &PgPool) -> i64 {
        sqlx::query_scalar(
            "INSERT INTO pvm_bingo.bingos (name, guild_id, starts_at, ends_at, board_rows, board_columns)
             VALUES ('Winter', 1, '2026-12-01T00:00:00Z', '2027-01-08T00:00:00Z', 3, 3) RETURNING id",
        )
        .fetch_one(pool)
        .await
        .unwrap()
    }

    async fn linked_player(pool: &PgPool, bingo_id: i64, discord_id: i64, name: &str) -> i64 {
        let JoinOutcome::Joined(participant) =
            participants::join(pool, bingo_id, discord_id, false)
                .await
                .unwrap()
        else {
            panic!("expected a fresh join");
        };
        participants::linking::link_name(pool, participant.id, name)
            .await
            .unwrap();
        participant.id
    }

    #[sqlx::test]
    async fn a_request_is_found_with_the_old_and_new_name(pool: PgPool) {
        let bingo_id = bingo(&pool).await;
        let id = linked_player(&pool, bingo_id, 1, "Example").await;

        request(&pool, id, "Test Player", Some("Example"))
            .await
            .unwrap();

        let pending = find_pending(&pool, bingo_id, 1).await.unwrap().unwrap();
        assert_eq!(pending.requested_name, "Test Player");
        assert_eq!(pending.previous_name.as_deref(), Some("Example"));
        assert_eq!(pending.discord_id, 1);
    }

    #[sqlx::test]
    async fn asking_again_replaces_the_open_request(pool: PgPool) {
        let bingo_id = bingo(&pool).await;
        let id = linked_player(&pool, bingo_id, 1, "Example").await;
        request(&pool, id, "First Try", Some("Example"))
            .await
            .unwrap();

        request(&pool, id, "Second Try", Some("Example"))
            .await
            .unwrap();

        assert_eq!(count_pending(&pool, bingo_id).await.unwrap(), 1);
        let pending = find_pending(&pool, bingo_id, 1).await.unwrap().unwrap();
        assert_eq!(pending.requested_name, "Second Try");
    }

    #[sqlx::test]
    async fn approving_changes_the_name_and_closes_the_request(pool: PgPool) {
        let bingo_id = bingo(&pool).await;
        let id = linked_player(&pool, bingo_id, 1, "Example").await;
        request(&pool, id, "Test Player", Some("Example"))
            .await
            .unwrap();
        let pending = find_pending(&pool, bingo_id, 1).await.unwrap().unwrap();

        let outcome = approve(&pool, pending.id, 99).await.unwrap();

        assert_eq!(outcome, ApproveOutcome::Approved);
        let stored = participants::find(&pool, bingo_id, 1)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(stored.runescape_name.as_deref(), Some("Test Player"));
        assert_eq!(find_pending(&pool, bingo_id, 1).await.unwrap(), None);
        assert_eq!(
            approve(&pool, pending.id, 99).await.unwrap(),
            ApproveOutcome::NotPending
        );
    }

    #[sqlx::test]
    async fn approving_a_name_someone_else_took_changes_nothing_and_keeps_the_request(
        pool: PgPool,
    ) {
        let bingo_id = bingo(&pool).await;
        let id = linked_player(&pool, bingo_id, 1, "Example").await;
        request(&pool, id, "Test Player", Some("Example"))
            .await
            .unwrap();
        linked_player(&pool, bingo_id, 2, "test player").await;
        let pending = find_pending(&pool, bingo_id, 1).await.unwrap().unwrap();

        let outcome = approve(&pool, pending.id, 99).await.unwrap();

        assert_eq!(outcome, ApproveOutcome::NameTaken);
        let stored = participants::find(&pool, bingo_id, 1)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(stored.runescape_name.as_deref(), Some("Example"));
        assert!(find_pending(&pool, bingo_id, 1).await.unwrap().is_some());
    }

    #[sqlx::test]
    async fn denying_keeps_the_name_and_closes_the_request(pool: PgPool) {
        let bingo_id = bingo(&pool).await;
        let id = linked_player(&pool, bingo_id, 1, "Example").await;
        request(&pool, id, "Test Player", Some("Example"))
            .await
            .unwrap();
        let pending = find_pending(&pool, bingo_id, 1).await.unwrap().unwrap();

        assert!(deny(&pool, pending.id, 99).await.unwrap());
        assert!(!deny(&pool, pending.id, 99).await.unwrap());

        let stored = participants::find(&pool, bingo_id, 1)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(stored.runescape_name.as_deref(), Some("Example"));
        assert_eq!(find_pending(&pool, bingo_id, 1).await.unwrap(), None);
    }

    #[sqlx::test]
    async fn a_new_request_can_follow_a_decided_one(pool: PgPool) {
        let bingo_id = bingo(&pool).await;
        let id = linked_player(&pool, bingo_id, 1, "Example").await;
        request(&pool, id, "Test Player", Some("Example"))
            .await
            .unwrap();
        let first = find_pending(&pool, bingo_id, 1).await.unwrap().unwrap();
        deny(&pool, first.id, 99).await.unwrap();

        request(&pool, id, "Other Name", Some("Example"))
            .await
            .unwrap();

        let second = find_pending(&pool, bingo_id, 1).await.unwrap().unwrap();
        assert_ne!(second.id, first.id);
        assert_eq!(second.requested_name, "Other Name");
    }

    #[sqlx::test]
    async fn the_list_is_oldest_first_pages_and_skips_removed_participants(pool: PgPool) {
        let bingo_id = bingo(&pool).await;
        for (discord_id, name) in [(1, "One"), (2, "Two"), (3, "Three")] {
            let id = linked_player(&pool, bingo_id, discord_id, name).await;
            request(&pool, id, &format!("New {name}"), Some(name))
                .await
                .unwrap();
        }
        let removed = participants::find(&pool, bingo_id, 3)
            .await
            .unwrap()
            .unwrap();
        participants::removal::remove(&pool, removed.id, 99, false)
            .await
            .unwrap();

        assert_eq!(count_pending(&pool, bingo_id).await.unwrap(), 2);
        let first = list_pending(&pool, bingo_id, 1, 0).await.unwrap();
        let second = list_pending(&pool, bingo_id, 1, 1).await.unwrap();

        assert_eq!(first[0].discord_id, 1);
        assert_eq!(second[0].discord_id, 2);
    }

    #[sqlx::test]
    async fn requests_are_only_listed_for_their_own_bingo(pool: PgPool) {
        let bingo_id = bingo(&pool).await;
        let id = linked_player(&pool, bingo_id, 1, "Example").await;
        request(&pool, id, "Test Player", Some("Example"))
            .await
            .unwrap();

        assert_eq!(count_pending(&pool, bingo_id + 1).await.unwrap(), 0);
    }
}
